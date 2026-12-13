//! Local, synchronized display frames for the worker compositor. The subscriber
//! only receives three scratch images. It never receives a physical scanout,
//! register mapping, control socket, or capture of an instrument settings page.
use makepad_widgets::{Cx, makepad_platform::makepad_hal::{
    self as hal, backend::gl::dma_capture::{self, Buffer, BufferLease, BufferPool, Frame},
    linux_ipc::{Channel, Never},
}};
use std::{
    fs::{self, OpenOptions}, io::{self, Read, Write}, net::Shutdown,
    os::{fd::{AsRawFd, FromRawFd, OwnedFd}, linux::net::SocketAddrExt, unix::net::{SocketAddr, UnixListener, UnixStream}},
    sync::{Arc, Mutex, OnceLock, atomic::{AtomicBool, AtomicU64, Ordering}, mpsc},
    time::Duration,
};

const COUNT: usize = 3;
const XR24: u32 = u32::from_le_bytes(*b"XR24");
static PHYSICAL: OnceLock<bool> = OnceLock::new();
static SERVER: OnceLock<()> = OnceLock::new();
// Zero blocks sharing. A new public scene receives its own strictly increasing threshold.
static MINIMUM_SERIAL: AtomicU64 = AtomicU64::new(0);
static SESSION: Mutex<Option<UnixStream>> = Mutex::new(None);

/// Called before the Draw event is handed to the instrument widgets. A public
/// scene must have already completed a fresh presentation after closing settings.
pub fn before_draw(cx: &mut Cx, safe: bool, public_after: &mut Option<u64>) {
    if !*PHYSICAL.get_or_init(|| std::env::var_os("MAKEPAD_DSO_PANEL").is_some()) { return; }
    let Some(key) = cx.linux_capture_window(0) else { return; };
    SERVER.get_or_init(|| {
        if let Err(e) = std::thread::Builder::new().name("dso-frame-export".into()).spawn(move || {
            if let Err(e) = listen(key) { eprintln!("DSO local display frames: {e}"); }
        }) { eprintln!("DSO local frame worker: {e}"); }
    });
    let min = crate::shared_frame_policy::allowed_after(public_after, safe,
        cx.frame_submission_serial(), cx.frame_completed_serial());
    if min == 0 { revoke(); } else { MINIMUM_SERIAL.store(min, Ordering::Release); }

}

pub fn revoke() {
    if MINIMUM_SERIAL.swap(0, Ordering::AcqRel) != 0 {
        if let Some(stream)=SESSION.lock().unwrap().as_ref() { let _=stream.shutdown(Shutdown::Both); }
    }
}

type Window = (u32, hal::Id);
fn listen(key: Window) -> io::Result<()> {
    let listener=UnixListener::bind_addr(&SocketAddr::from_abstract_name("makepad-rigol-frames")?)?;
    for stream in listener.incoming() {
        let stream=stream?;
        let min=MINIMUM_SERIAL.load(Ordering::Acquire);
        if min==0 || peer_uid(&stream)? != 1701 { continue; }
        {
            let mut current=SESSION.lock().unwrap();
            if MINIMUM_SERIAL.load(Ordering::Acquire)!=min { continue; }
            *current=Some(stream.try_clone()?);
        }
        if let Err(e)=serve(key,stream,min) {
            if !matches!(e.kind(),io::ErrorKind::BrokenPipe|io::ErrorKind::ConnectionReset|io::ErrorKind::UnexpectedEof) {
                eprintln!("DSO local display session: {e}");
            }
        }
        *SESSION.lock().unwrap()=None;
    }
    Ok(())
}

fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
    #[repr(C)] struct Cred { pid:i32, uid:u32, gid:u32 }
    unsafe extern "C" { fn getsockopt(fd:i32,level:i32,opt:i32,value:*mut Cred,len:*mut u32)->i32; }
    let mut c=Cred{pid:0,uid:0,gid:0};
    let mut size=std::mem::size_of::<Cred>() as u32;
    if unsafe {getsockopt(stream.as_raw_fd(),1,17,&mut c,&mut size)} != 0 { return Err(io::Error::last_os_error()); }
    Ok(c.uid)
}

#[link(name="drm")]
unsafe extern "C" {
    fn drmModeCreateDumbBuffer(fd:i32,width:u32,height:u32,bpp:u32,flags:u32,handle:*mut u32,pitch:*mut u32,size:*mut u64)->i32;
    fn drmPrimeHandleToFD(fd:i32,handle:u32,flags:u32,prime:*mut i32)->i32;
}
fn prime(card:i32, handle:u32) -> io::Result<OwnedFd> {
    let mut fd=-1;
    if unsafe {drmPrimeHandleToFD(card, handle, 0o2000000, &mut fd)} != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe {OwnedFd::from_raw_fd(fd)})
}

fn images(w:u32,h:u32) -> io::Result<(Vec<Buffer>,Vec<OwnedFd>)> {
    // The allocation descriptor is not master and never leaves this function.
    // Closing it releases the GEM handles; exported dma-bufs retain each scratch allocation.
    let card=OpenOptions::new().read(true).write(true).open("/dev/dri/card0")?;
    let mut sinks=Vec::with_capacity(COUNT);
    let mut public=Vec::with_capacity(COUNT);
    for _ in 0..COUNT {
        let (mut handle,mut stride,mut size)=(0,0,0);
        if unsafe {drmModeCreateDumbBuffer(card.as_raw_fd(),w,h,32,0,&mut handle,&mut stride,&mut size)} != 0 {
            return Err(io::Error::last_os_error());
        }
        if stride < 4*w || size < u64::from(stride)*u64::from(h) {return Err(io::Error::other("invalid capture pitch"));}
        // The first export fixes the dma-buf's access mode, also for later exports.
        // The local EGL image is a GPU render target; neither process needs a writable CPU mapping.
        let share=prime(card.as_raw_fd(),handle)?;
        let fd=Arc::new(share.try_clone()?);
        public.push(share);
        sinks.push(Buffer { fd, storage:[w,h], stride, offset:0, fourcc:XR24 });
    }
    Ok((sinks,public))
}

fn packet(tag:&[u8;4], slot:usize, seq:u64) -> [u8;16] {
    let mut p=[0;16];
    p[..4].copy_from_slice(tag);p[4..8].copy_from_slice(&(slot as u32).to_le_bytes());p[8..].copy_from_slice(&seq.to_le_bytes());p
}
struct Held { seq:u64, _lease:BufferLease }
fn releases(mut reader:UnixStream, held:&Mutex<[Option<Held>;COUNT]>) -> io::Result<()> {
    let mut p=[0;16];
    loop {
        reader.read_exact(&mut p)?;
        let mut slots=held.lock().unwrap();
        let idx=crate::shared_frame_policy::release(&p,|i|slots.get(i)?.as_ref().map(|h|h.seq))
            .ok_or_else(||io::Error::new(io::ErrorKind::InvalidData,"invalid display buffer release"))?;
        slots[idx]=None;
    }
}

fn serve(key:Window, mut stream:UnixStream, min:u64) -> io::Result<()> {
    let modes=fs::read_to_string("/sys/class/drm/card0-DSI-1/modes")?;
    let (w,h)=modes.lines().next().and_then(|s|s.split_once('x')).and_then(|(w,h)|Some((w.parse::<u32>().ok()?,h.parse::<u32>().ok()?)))
        .filter(|&(w,h)|w>0 && h>0 && w<=4096 && h<=4096).ok_or_else(||io::Error::other("invalid panel dimensions"))?;
    let (buffers,public)=images(w,h)?;
    stream.set_write_timeout(Some(Duration::from_secs(1)))?;
    let mut header=[0u8;20];
    header[..4].copy_from_slice(b"DSF1");header[4..8].copy_from_slice(&w.to_le_bytes());header[8..12].copy_from_slice(&h.to_le_bytes());
    header[12..16].copy_from_slice(b"XR24");header[16..].copy_from_slice(&(COUNT as u32).to_le_bytes());
    stream.write_all(&header)?;
    let sender:Channel<(u64,OwnedFd),Never>=stream.try_clone()?.into();
    for (i,fd) in public.into_iter().enumerate() { sender.send(((i as u64)<<32|u64::from(buffers[i].stride),fd))?; }
    drop(sender);
    let mut pool=BufferPool::new(buffers);
    let (ready,frames)=mpsc::sync_channel(COUNT);
    let reg=dma_capture::register_serial(key,move |serial| {
        if serial<min || MINIMUM_SERIAL.load(Ordering::Acquire)!=min { return None; }
        let lease=pool.try_acquire()?;
        let buffer=lease.buffer().clone();
        let ready=ready.clone();
        Some(Frame{buffer,cursor:None,done:Some(Box::new(move |result| {
            if result.is_ok() {let _=ready.try_send(lease);}
        }))})
    });
    let held=Mutex::new(std::array::from_fn(|_|None));
    let alive=AtomicBool::new(true);
    let reader=stream.try_clone()?;
    std::thread::scope(|scope| {
        scope.spawn(|| { let _=releases(reader,&held); alive.store(false,Ordering::Release); });
        let mut seq=0u64;
        while alive.load(Ordering::Acquire) && MINIMUM_SERIAL.load(Ordering::Acquire)==min {
            let lease=match frames.recv_timeout(Duration::from_millis(100)) {
                Ok(v)=>v, Err(mpsc::RecvTimeoutError::Timeout)=>continue, Err(_)=>break,
            };
            if MINIMUM_SERIAL.load(Ordering::Acquire)!=min {break;}
            seq+=1;
            let idx=lease.index();
            held.lock().unwrap()[idx]=Some(Held{seq,_lease:lease});
            if stream.write_all(&packet(b"FRAM",idx,seq)).is_err(){break;}
        }
        drop(reg);
        let _=stream.shutdown(Shutdown::Both);
    });
    Ok(())
}
