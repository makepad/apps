//! One on-demand read of the companion's complete calibrated RAW aperture.
//! A separate SCPI connection keeps its transfer selections private. The status,
//! range, calibration and data execute in a single companion transaction.
use super::*;
use crate::raw_record::Record;

pub(crate) type Download = mpsc::Receiver<Result<Record, String>>;

// OOS retains at most 24 MiB of WORD samples for a deep RAW acquisition.
// Request one sentinel point beyond that limit to detect a larger source.
const MAX_POINTS: usize = 12 << 20;

impl Capture {
    pub(crate) fn direct(&self) -> bool { matches!(self.control, ControlTransport::Scope) }

    pub(crate) fn freeze_full(&self, channel: Channel) -> Result<Download,String> {
        let (addr,serial) = self.shared.deep_endpoint.lock().unwrap().clone()
            .ok_or("Complete RAW capture needs a connected SCPI instrument")?;
        let shared = self.shared.clone();
        if shared.deep_busy.swap(true,Ordering::AcqRel) {
            return Err("RAW transfer already in progress".into());
        }
        let session=self.session_started();
        let (tx,rx) = mpsc::sync_channel(1);
        if let Err(e) = thread::Builder::new().name("dso-frozen-raw".into()).spawn(move || {
            let result = fetch(addr,&serial,channel).and_then(|mut record|{
                if *shared.session_started.lock().unwrap()!=session {return Err(invalid("The acquisition session changed during the RAW transfer"));}
                record.session=session;
                Ok(record)
            });
            shared.deep_busy.store(false,Ordering::Release);
            let _ = tx.send(result.map_err(|e| e.to_string()));
        }) {
            self.shared.deep_busy.store(false,Ordering::Release);
            return Err(e.to_string());
        }
        Ok(rx)
    }
}

fn fetch(addr:SocketAddr, serial:&str, ch:Channel) -> io::Result<Record> {
    let socket = TcpStream::connect_timeout(&addr,TIMEOUT)?;
    socket.set_read_timeout(Some(Duration::from_secs(15)))?;
    socket.set_write_timeout(Some(TIMEOUT))?;
    let mut input = BufReader::new(socket);
    if check_instrument(&mut input)? != serial { return Err(invalid("Connected instrument changed")); }
    let n=ch.number();
    writeln!(input.get_mut(),":SYST:STAT?;:CHAN{n}:DISP?;:CHAN{n}:UNIT?;:CHAN{n}:SCAL?;:CHAN{n}:OFFS?;:WAV:SOUR CHAN{n};:WAV:MODE RAW;:WAV:FORM WORD;:WAV:STAR 1;:WAV:STOP {};:WAV:PRE?;:WAV:DATA?;:WAV:MODE NORM",MAX_POINTS+1)?;
    read_record(&mut input,ch)
}

fn read_record(input:&mut impl BufRead, channel:Channel) -> io::Result<Record> {
    let mut reply = Response { input, scratch: Vec::new() };
    let status = reply.field(b';')?;
    let id = hardware_counter(status)?;
    if !status.split_once(" wave_raw ").is_some_and(|(_,tail)|tail.split_whitespace().next()==Some("yes")) {
        return Err(invalid("Instrument has no certified deep RAW record"));
    }
    if reply.field(b';')? != "1" || !reply.field(b';')?.starts_with("VOLT") {
        return Err(invalid("Input is off or its unit is not volts"));
    }
    let scale = positive(reply.field(b';')?,"V/div")?;
    let offset = finite(reply.field(b';')?,"offset")?;
    let cal = Calibration::parse_mode(reply.field(b';')?,"2")?;
    if !(2..=MAX_POINTS).contains(&cal.points) {
        return Err(invalid("RAW aperture is empty or exceeds the supported record length"));
    }
    let mut payload=Vec::new();
    read_block(reply.input,cal.points,&mut payload,b'\n')?;
    let trace=decode(&cal,&payload,Vec::new())?;
    let data=Arc::new(PhaseSamples { samples:trace.samples,x_origin:cal.first_time,x_increment:cal.time_step });
    let extrema=crate::raw_record::block_extrema(&data.samples);
    Ok(Record { session:None,id,channel,scale,offset,data,deep:true,extrema })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_past_stream_aperture_and_keeps_terminal_impulse_and_raw_origin() {
        let n=100_003;
        let mut reply=format!("ok hw frames 231 wave_pairs yes wave_raw yes;1;VOLT;0.25;-0.01;1,2,{n},1,0.000000005,-0.008,2,0.001,32000,100;#6{}",2*n).into_bytes();
        reply.reserve(2*n+1);
        for i in 0..n {
            let code:u16=if i==n-1 {31000} else {32100};
            reply.extend(code.to_le_bytes());
        }
        reply.push(b'\n');
        let r=read_record(&mut &reply[..],Channel::Ch3).unwrap();
        assert_eq!((r.id,r.channel,r.scale,r.offset),(231,Channel::Ch3,0.25,-0.01));
        assert_eq!(r.data.samples[n-1],-1.1);
        assert_eq!(r.time(n-1),-0.008-2.*5e-9+(n-1) as f64*5e-9);
        assert!(read_record(&mut &reply[..reply.len()-3],Channel::Ch3).is_err());
        assert!(read_record(&mut &b"ok hw frames 231 wave_pairs yes wave_raw no;"[..],Channel::Ch3).is_err());
    }
}
