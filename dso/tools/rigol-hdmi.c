// SPDX-License-Identifier: MIT
// Lossless XR24 scanout for the Makepad desktop. The DRM descriptor is a
// connector-only lease from the physical DSO, never the card master.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/file.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <unistd.h>
#include <xf86drm.h>
#include <xf86drmMode.h>
#include <drm_fourcc.h>

enum { BUFFER_COUNT = 3 };
typedef struct { uint32_t handle, fb, stride; } Buffer;
enum { FB_ID, CRTC_ID, SRC_X, SRC_Y, SRC_W, SRC_H, DST_X, DST_Y, DST_W, DST_H, PLANE_PROPS };
typedef struct {
    uint32_t id, prop[PLANE_PROPS], zpos;
    uint64_t original_z;
    uint32_t blend;
    uint64_t original_blend, premultiplied;
} Plane;
typedef struct {
    int fd, marker, active, displayed;
    uint32_t crtc, connector, format;
    drmModeModeInfo mode;
    Buffer buffers[BUFFER_COUNT];
    Plane primary, overlay;
    Buffer scope[BUFFER_COUNT];
    uint32_t scope_width, scope_height;
    int overlay_visible;
} Session;

static int plane_info(int fd, uint32_t id, Plane *out, uint64_t *type) {
    static const char *names[PLANE_PROPS] = {
        "FB_ID", "CRTC_ID", "SRC_X", "SRC_Y", "SRC_W", "SRC_H",
        "CRTC_X", "CRTC_Y", "CRTC_W", "CRTC_H",
    };
    drmModeObjectProperties *props=drmModeObjectGetProperties(fd,id,DRM_MODE_OBJECT_PLANE);
    if (!props) return errno ? -errno : -ENOENT;
    Plane p={.id=id};
    *type=UINT64_MAX;
    for (uint32_t i=0;i<props->count_props;i++) {
        drmModePropertyRes *prop=drmModeGetProperty(fd,props->props[i]);
        if (!prop) continue;
        for (int j=0;j<PLANE_PROPS;j++)
            if (!strcmp(prop->name,names[j])) p.prop[j]=prop->prop_id;
        if (!strcmp(prop->name,"type")) *type=props->prop_values[i];
        if (!strcmp(prop->name,"zpos") && !(prop->flags&DRM_MODE_PROP_IMMUTABLE)
            && prop->count_values==2 && prop->values[0]==0 && prop->values[1]>=1) {
            p.zpos=prop->prop_id; p.original_z=props->prop_values[i];
        }
        if (!strcmp(prop->name,"pixel blend mode")) {
            p.blend=prop->prop_id; p.original_blend=props->prop_values[i]; p.premultiplied=UINT64_MAX;
            for (int e=0;e<prop->count_enums;e++)
                if (!strcmp(prop->enums[e].name,"Pre-multiplied")) p.premultiplied=prop->enums[e].value;
        }
        drmModeFreeProperty(prop);
    }
    drmModeFreeObjectProperties(props);
    if (!p.zpos) return -ENOTSUP;
    for (int j=0;j<PLANE_PROPS;j++) if (!p.prop[j]) return -ENOTSUP;
    *out=p;
    return 0;
}

static int find_underlay(Session *s) {
    if (drmSetClientCap(s->fd,DRM_CLIENT_CAP_ATOMIC,1)) return -errno;
    drmModePlaneRes *planes=drmModeGetPlaneResources(s->fd);
    if (!planes) return -errno;
    for (uint32_t i=0;i<planes->count_planes;i++) {
        drmModePlane *p=drmModeGetPlane(s->fd,planes->planes[i]);
        if (!p) continue;
        Plane info; uint64_t type=UINT64_MAX;
        if (!plane_info(s->fd,p->plane_id,&info,&type)) {
            uint32_t want=type==DRM_PLANE_TYPE_PRIMARY ? DRM_FORMAT_ARGB8888 : DRM_FORMAT_XRGB8888;
            int supported=0;
            for (uint32_t f=0;f<p->count_formats;f++) supported |= p->formats[f]==want;
            if (supported && type==DRM_PLANE_TYPE_PRIMARY && (!info.blend || info.premultiplied!=UINT64_MAX))
                s->primary=info;
            if (supported && type==DRM_PLANE_TYPE_OVERLAY && !p->crtc_id && !p->fb_id) s->overlay=info;
        }
        drmModeFreePlane(p);
    }
    drmModeFreePlaneResources(planes);
    return s->primary.id && s->overlay.id ? 0 : -ENOTSUP;
}

static int lease(void) {
    struct sockaddr_un address = {.sun_family = AF_UNIX, .sun_path = "\0makepad-rigol-hdmi"};
    int sock = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    if (sock < 0) return -errno;
    struct timeval timeout = {.tv_sec = 1};
    setsockopt(sock, SOL_SOCKET, SO_RCVTIMEO, &timeout, sizeof timeout);
    setsockopt(sock, SOL_SOCKET, SO_SNDTIMEO, &timeout, sizeof timeout);
    if (connect(sock, (struct sockaddr *)&address, offsetof(struct sockaddr_un, sun_path) + sizeof("\0makepad-rigol-hdmi")-1)) {
        int e = errno; close(sock); return -e;
    }
    struct ucred peer;
    socklen_t length = sizeof peer;
    if (getsockopt(sock, SOL_SOCKET, SO_PEERCRED, &peer, &length) || length != sizeof peer || peer.uid != 0) {
        close(sock); return -EACCES;
    }
    char byte;
    struct iovec iov = {&byte,1};
    union { struct cmsghdr alignment; char bytes[CMSG_SPACE(sizeof(int))]; } control;
    struct msghdr msg = {.msg_iov=&iov,.msg_iovlen=1,.msg_control=&control,.msg_controllen=sizeof control};
    ssize_t n = recvmsg(sock,&msg,MSG_CMSG_CLOEXEC);
    close(sock);
    if (n != 1) return -ENODEV;
    struct cmsghdr *header = CMSG_FIRSTHDR(&msg);
    if (!header || (msg.msg_flags & MSG_CTRUNC) || header->cmsg_type != SCM_RIGHTS ||
        header->cmsg_level != SOL_SOCKET || header->cmsg_len != CMSG_LEN(sizeof(int))) return -EPROTO;
    int fd; memcpy(&fd,CMSG_DATA(header),sizeof fd);
    return fd;
}

static int topology(Session *s, uint32_t w, uint32_t h) {
    drmModeRes *r = drmModeGetResources(s->fd);
    if (!r) return -errno;
    // Reject an unconfined master, as well as an incomplete lease.
    if (r->count_crtcs != 1 || r->count_connectors != 1) { drmModeFreeResources(r); return -EACCES; }
    s->crtc=r->crtcs[0]; s->connector=r->connectors[0];
    drmModeFreeResources(r);
    drmModeConnector *c=drmModeGetConnector(s->fd,s->connector);
    if (!c) return -errno;
    int hz=0;
    if (c->connector_type == DRM_MODE_CONNECTOR_HDMIA && c->connection == DRM_MODE_CONNECTED) {
        for (int i=0;i<c->count_modes;i++) {
            drmModeModeInfo *m=&c->modes[i];
            if (m->hdisplay==w && m->vdisplay==h && !(m->flags & DRM_MODE_FLAG_INTERLACE)
                && m->vrefresh > (unsigned)hz && m->vrefresh <= 60) {
                s->mode=*m; hz=m->vrefresh;
            }
        }
    }
    drmModeFreeConnector(c);
    return hz ? 0 : -ENODEV;
}

static int buffer_init(Session *s, Buffer *b) {
    struct drm_mode_create_dumb create={.width=s->mode.hdisplay,.height=s->mode.vdisplay,.bpp=32};
    if (drmIoctl(s->fd,DRM_IOCTL_MODE_CREATE_DUMB,&create)) return -errno;
    b->handle=create.handle; b->stride=create.pitch;
    uint32_t handles[4]={b->handle}, strides[4]={b->stride}, offsets[4]={0};
    if (drmModeAddFB2(s->fd,create.width,create.height,s->format,handles,strides,offsets,&b->fb,0)) return -errno;
    return 0;
}

/* All overlay calls are serialized with primary page flips on the lease thread.
 * A blocking atomic commit has retired its previous scanout before returning. */
static int prop_add(drmModeAtomicReq *req, uint32_t obj, uint32_t prop, uint64_t value) {
    int n=drmModeAtomicAddProperty(req,obj,prop,value);
    return n<0 ? n : 0;
}

static int overlay_update(Session *s, int slot, int x, int y, uint32_t w, uint32_t h, uint32_t flags) {
    drmModeAtomicReq *req=drmModeAtomicAlloc();
    if (!req) return -ENOMEM;
    const Plane *p=&s->overlay;
    const uint64_t values[PLANE_PROPS]={
        slot<0 ? 0 : s->scope[slot].fb, slot<0 ? 0 : s->crtc, 0,0,
        (uint64_t)s->scope_width<<16,(uint64_t)s->scope_height<<16,
        (uint32_t)x,(uint32_t)y,w,h,
    };
    int err=0;
    for (int i=0;i<(slot<0 ? 2 : PLANE_PROPS) && !err;i++)
        err=prop_add(req,p->id,p->prop[i],values[i]);
    if (!err) err=prop_add(req,p->id,p->zpos,slot<0 ? p->original_z : 0);
    if (!err) err=prop_add(req,s->primary.id,s->primary.zpos,slot<0 ? s->primary.original_z : 1);
    if (!err && s->primary.blend) err=prop_add(req,s->primary.id,s->primary.blend,
        slot<0 ? s->primary.original_blend : s->primary.premultiplied);
    if (!err && drmModeAtomicCommit(s->fd,req,flags,NULL)) err=-errno;
    drmModeAtomicFree(req);
    return err;
}

int mp_hdmi_overlay_disable(void *context) {
    Session *s=context;
    if (!s) return -EINVAL;
    if (!s->overlay_visible) return 0;
    int err=overlay_update(s,-1,0,0,0,0,0);
    if (!err) s->overlay_visible=0;
    return err;
}

static void release_scope_images(Session *s) {
    for (int i=0;i<BUFFER_COUNT;i++) {
        Buffer *b=&s->scope[i];
        if (b->fb) drmModeRmFB(s->fd,b->fb);
        if (b->handle) drmCloseBufferHandle(s->fd,b->handle);
        *b=(Buffer){0};
    }
    s->scope_width=s->scope_height=0;
}

int mp_hdmi_overlay_close(void *context) {
    Session *s=context;
    int err=mp_hdmi_overlay_disable(s);
    if (err) return err;
    release_scope_images(s);
    return 0;
}

int mp_hdmi_overlay_open(void *context,uint32_t w,uint32_t h,const int fds[BUFFER_COUNT],
                         const uint32_t strides[BUFFER_COUNT]) {
    Session *s=context;
    if (!s || !s->active || !w || !h || w>4096 || h>4096 || !fds || !strides) return -EINVAL;
    if (s->format!=DRM_FORMAT_ARGB8888 || !s->overlay.id) return -ENOTSUP;
    if (s->scope_width) return -EBUSY;
    struct stat images[BUFFER_COUNT];
    int err=0;
    for (int i=0;i<BUFFER_COUNT;i++) {
        int flags=fcntl(fds[i],F_GETFL);
        if (flags<0 || fstat(fds[i],&images[i])) {err=-errno; break;}
        if ((flags&O_ACCMODE)!=O_RDONLY || strides[i]<4*w || (strides[i]&3) ||
            images[i].st_size<0 || (uint64_t)images[i].st_size<(uint64_t)(h-1)*strides[i]+4*w) {
            err=-EINVAL; break;
        }
        for (int j=0;j<i;j++)
            if (images[i].st_dev==images[j].st_dev && images[i].st_ino==images[j].st_ino) {err=-EINVAL; break;}
        if (err) break;
        Buffer *b=&s->scope[i];
        if (drmPrimeFDToHandle(s->fd,fds[i],&b->handle)) {err=-errno; break;}
        uint32_t handles[4]={b->handle},pitches[4]={strides[i]},offsets[4]={0};
        if (drmModeAddFB2(s->fd,w,h,DRM_FORMAT_XRGB8888,handles,pitches,offsets,&b->fb,0)) {err=-errno; break;}
    }
    if (err) {release_scope_images(s); return err;}
    s->scope_width=w; s->scope_height=h;
    return 0;
}

static int overlay_rect(Session *s,uint32_t slot,int x,int y,uint32_t w,uint32_t h) {
    return s && s->active && s->scope_width && slot<BUFFER_COUNT && x>=0 && y>=0 && w && h
        && (uint64_t)(uint32_t)x+w<=s->mode.hdisplay && (uint64_t)(uint32_t)y+h<=s->mode.vdisplay;
}

int mp_hdmi_overlay_test(void *context,uint32_t slot,int x,int y,uint32_t w,uint32_t h) {
    Session *s=context;
    return overlay_rect(s,slot,x,y,w,h) ? overlay_update(s,(int)slot,x,y,w,h,DRM_MODE_ATOMIC_TEST_ONLY) : -EINVAL;
}

int mp_hdmi_overlay_present(void *context,uint32_t slot,int x,int y,uint32_t w,uint32_t h) {
    Session *s=context;
    if (!overlay_rect(s,slot,x,y,w,h)) return -EINVAL;
    int err=overlay_update(s,(int)slot,x,y,w,h,0);
    if (!err) s->overlay_visible=1;
    return err;
}

uint32_t mp_hdmi_window_fourcc(void *context) {
    Session *s=context;
    return s ? s->format : 0;
}

void mp_hdmi_close(void *context) {
    Session *s=context;
    if (!s) return;
    mp_hdmi_overlay_disable(s);
    if (s->active) drmModeSetCrtc(s->fd,s->crtc,0,0,0,NULL,0,NULL);
    release_scope_images(s);
    if (s->marker>=0) close(s->marker);
    for (int i=0;i<BUFFER_COUNT;i++) {
        Buffer *b=&s->buffers[i];
        if (b->fb) drmModeRmFB(s->fd,b->fb);
        if (b->handle) {
            struct drm_mode_destroy_dumb destroy={.handle=b->handle};
            drmIoctl(s->fd,DRM_IOCTL_MODE_DESTROY_DUMB,&destroy);
        }
    }
    close(s->fd); free(s);
}

static int open_head(uint32_t w,uint32_t h,void **out,int underlay) {
    if (!out || !w || !h) return -EINVAL;
    *out=NULL;
    int fd=lease(); if (fd<0) return fd;
    Session *s=calloc(1,sizeof *s);
    if (!s) {close(fd); return -ENOMEM;}
    s->fd=fd; s->marker=-1;
    int err=topology(s,w,h);
    if (err) goto failed;
    s->format=underlay && !find_underlay(s) ? DRM_FORMAT_ARGB8888 : DRM_FORMAT_XRGB8888;
    for (int i=0;i<BUFFER_COUNT;i++) if ((err=buffer_init(s,&s->buffers[i]))) goto failed;
    if (drmModeSetCrtc(fd,s->crtc,s->buffers[0].fb,0,0,&s->connector,1,&s->mode)) {err=-errno;goto failed;}
    s->active=1;
    s->marker=open("/run/user/1701/wm-hdmi-active",O_CREAT|O_RDWR|O_NOFOLLOW|O_CLOEXEC,0600);
    if (s->marker<0 || flock(s->marker,LOCK_EX|LOCK_NB)) {err=-errno;goto failed;}
    *out=s; return 0;
failed:
    mp_hdmi_close(s); return err;
}

int mp_hdmi_open(uint32_t w,uint32_t h,void **out) {
    return open_head(w,h,out,0);
}

int mp_hdmi_open_underlay(uint32_t w,uint32_t h,void **out) {
    int err=open_head(w,h,out,1);
    return err==-EINVAL || err==-ENOTSUP ? open_head(w,h,out,0) : err;
}

int mp_hdmi_buffer(void *context,uint32_t i,int *out_fd,uint32_t *out_stride) {
    Session *s=context;
    if (!s || i>=BUFFER_COUNT || !out_fd || !out_stride) return -EINVAL;
    if (drmPrimeHandleToFD(s->fd,s->buffers[i].handle,DRM_CLOEXEC|DRM_RDWR,out_fd)) return -errno;
    *out_stride=s->buffers[i].stride; return 0;
}

static void monitor_name(const drmModePropertyBlobRes *edid, char *out, size_t capacity) {
    static const uint8_t header[] = {0,255,255,255,255,255,255,0};
    if (!edid || !edid->data || edid->length<128 || memcmp(edid->data,header,sizeof header)) return;
    const uint8_t *base=edid->data;
    for (size_t offset=54; offset<=108; offset+=18) {
        const uint8_t *d=base+offset;
        if (d[0] || d[1] || d[2] || d[3]!=0xfc || d[4]) continue;
        size_t n=0;
        for (size_t i=5; i<18 && n+1<capacity && d[i] && d[i]!='\n'; ++i)
            out[n++]=(d[i]>=32 && d[i]<=126) ? (char)d[i] : '?';
        while (n && out[n-1]==' ') --n;
        out[n]='\0';
        return;
    }
}

// Optional v1 query. The panel displays the CRTC's programmed mode, which can
// differ from the monitor's preferred mode and from the Desk Link frame rate.
int mp_hdmi_display_info(void *context, uint32_t *width, uint32_t *height, uint32_t *refresh_millihz,
                         char *connector, size_t connector_len, char *monitor, size_t monitor_len) {
    Session *s=context;
    if (!width || !height || !refresh_millihz || !connector || !connector_len || !monitor || !monitor_len)
        return -EINVAL;
    *width=*height=*refresh_millihz=0;
    connector[0]=monitor[0]='\0';
    if (!s || !s->active) return -ENODEV;
    drmModeConnector *c=drmModeGetConnectorCurrent(s->fd,s->connector);
    if (!c) return -errno;
    drmModeCrtc *crtc=drmModeGetCrtc(s->fd,s->crtc);
    int err=0;
    if (!crtc) err=-errno;
    else if (!crtc->mode_valid || c->connection!=DRM_MODE_CONNECTED) err=-ENODEV;
    else {
        const drmModeModeInfo *m=&crtc->mode;
        uint64_t clock=(uint64_t)m->clock*1000000;
        uint64_t total=(uint64_t)m->htotal*m->vtotal;
        if (m->flags & DRM_MODE_FLAG_INTERLACE) clock*=2;
        if (m->flags & DRM_MODE_FLAG_DBLSCAN) total*=2;
        if (m->vscan>1) total*=m->vscan;
        *width=m->hdisplay;
        *height=m->vdisplay;
        *refresh_millihz=(clock && total) ? (uint32_t)((clock+total/2)/total) : m->vrefresh*1000;
        // topology() accepts only HDMI-A leases.
        snprintf(connector,connector_len,"HDMI-A-%u",c->connector_type_id);
        for (int i=0; i<c->count_props; ++i) {
            drmModePropertyRes *p=drmModeGetProperty(s->fd,c->props[i]);
            if (!p) continue;
            int is_edid=(p->flags & DRM_MODE_PROP_BLOB) && !strcmp(p->name,"EDID");
            drmModeFreeProperty(p);
            if (!is_edid) continue;
            if (c->prop_values[i]) {
                drmModePropertyBlobRes *edid=drmModeGetPropertyBlob(s->fd,(uint32_t)c->prop_values[i]);
                monitor_name(edid,monitor,monitor_len);
                if (edid) drmModeFreePropertyBlob(edid);
            }
            break;
        }
    }
    if (crtc) drmModeFreeCrtc(crtc);
    drmModeFreeConnector(c);
    return err;
}

int mp_hdmi_alive(void *context) {
    Session *s=context; if (!s || !s->active) return 0;
    drmModeConnector *c=drmModeGetConnectorCurrent(s->fd,s->connector);
    if (!c) return 0;
    int connected=c->connection==DRM_MODE_CONNECTED;
    drmModeFreeConnector(c);
    return connected;
}

int mp_hdmi_present(void *context,uint32_t i) {
    Session *s=context;
    if (!s || !s->active || i>=BUFFER_COUNT || i==(unsigned)s->displayed) return -EINVAL;
    // A timeout invalidates the entire session; no pending page flip can ever
    // write to a stack pointer or release a buffer that is still scanned out.
    int done=0;
    if (drmModePageFlip(s->fd,s->crtc,s->buffers[i].fb,DRM_MODE_PAGE_FLIP_EVENT,NULL)) return -errno;
    struct pollfd p={.fd=s->fd,.events=POLLIN};
    int ready;
    do { ready=poll(&p,1,250); } while (ready<0 && errno==EINTR);
    if (ready!=1 || !(p.revents&POLLIN)) return ready<0?-errno:-ETIMEDOUT;
    // All events on this private lease are ours. Inspect the kind and length;
    // there is a single outstanding flip and no other reader of this fd.
    unsigned char events[4096];
    ssize_t bytes=read(s->fd,events,sizeof events);
    if (bytes<=0) return bytes<0?-errno:-EIO;
    for (size_t pos=0;pos+sizeof(struct drm_event)<=(size_t)bytes;) {
        struct drm_event e; memcpy(&e,events+pos,sizeof e);
        if (e.length<sizeof e || e.length>(size_t)bytes-pos) return -EPROTO;
        if (e.type==DRM_EVENT_FLIP_COMPLETE) done=1;
        pos+=e.length;
    }
    if (!done) return -EIO;
    s->displayed=(int)i;
    return 0;
}
