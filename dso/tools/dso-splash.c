// One boot-time KMS scanout. The next DRM master can replace it at any time.
// Build with build-rigol-splash.py; no libdrm, EGL, GPU driver or image decoder.
#define _POSIX_C_SOURCE 200809L
#include <drm/drm.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/tiocl.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>
#include "dso-logo.h"

static volatile sig_atomic_t stopping;
static void stop(int sig) { (void)sig; stopping = 1; }

static void wait_poll(void) {
    const struct timespec interval = {.tv_nsec = 100000000};
    (void)nanosleep(&interval, NULL);
}

static int configure_vt(int fd, unsigned char target) {
    unsigned char arg[2] = {TIOCL_SETKMSGREDIRECT, target};
    return ioctl(fd, TIOCLINUX, arg);
}

static int dsi_connector(void) {
    char text[32] = {0};
    int fd = open("/sys/class/drm/card0-DSI-1/connector_id", O_RDONLY | O_CLOEXEC);
    if (fd < 0) return -1;
    ssize_t n = read(fd, text, sizeof(text) - 1);
    close(fd);
    return n > 0 ? atoi(text) : -1;
}

static int active_panel(int fd, unsigned id, struct drm_mode_crtc *crtc) {
    // Request a mode to avoid a force-probe; preserve the live panel timing.
    struct drm_mode_modeinfo mode;
    struct drm_mode_get_connector c = {
        .connector_id = id, .count_modes = 1, .modes_ptr = (uintptr_t)&mode
    };
    if (ioctl(fd, DRM_IOCTL_MODE_GETCONNECTOR, &c) < 0 ||
        c.connection != 1 || c.connector_type != DRM_MODE_CONNECTOR_DSI ||
        c.connector_type_id != 1 || !c.encoder_id) return -1;
    struct drm_mode_get_encoder e = {.encoder_id = c.encoder_id};
    if (ioctl(fd, DRM_IOCTL_MODE_GETENCODER, &e) < 0 || !e.crtc_id) return -1;
    crtc->crtc_id = e.crtc_id;
    return ioctl(fd, DRM_IOCTL_MODE_GETCRTC, crtc) == 0 && crtc->mode_valid &&
        crtc->mode.hdisplay == 1024 && crtc->mode.vdisplay == 600 ? 0 : -1;
}

// One bit for each started/completed hardware stage, then distinct app events.
// The last step is reserved for the actual scanout handoff.
enum { BOARD_READY = 18, SELECTED, VERIFIED, CALIBRATED, SCPI_UP,
       RENDERER_UP, PANEL_SELECTED, HANDOFF };
enum log_source { BOARD, MANAGER, ADC, RENDERER, LOG_COUNT };
#define BIT(n) (1u << (n))

struct log_cursor {
    ino_t inode;
    off_t offset;
    unsigned used;
    int overlong;
    char line[384];
};

struct progress {
    unsigned seen;
    int aborted;
    struct log_cursor logs[LOG_COUNT];
};

static int starts(const char *text, const char *prefix) {
    return strncmp(text, prefix, strlen(prefix)) == 0;
}

static void record_event(struct progress *p, enum log_source source, char *line) {
    if (p->aborted) return;
    if (source == BOARD) {
        // OOS appends uptime<TAB>state<TAB>stage<TAB>detail. FPGA loading and
        // calibration overlap; recording each stage separately preserves both.
        static const char *const stages[] = {
            "Linux", "FPGA image", "Calibration data", "Sample clock (PLL lock)",
            "Analog front ends", "ADC and memory set-up", "ADC data lanes",
            "Signal path", "Temperatures"
        };
        size_t t = strspn(line, "0123456789.");
        if (!t || line[0] == '.' || line[t] != '\t') return;
        char *state = line + t + 1;
        char *stage = strchr(state, '\t');
        if (!stage) return;
        *stage++ = 0;
        char *detail = strchr(stage, '\t');
        if (!detail) return;
        *detail = 0;
        if (!strcmp(state, "abort")) { p->aborted = 1; return; }
        if (!strcmp(state, "end")) { p->seen |= BIT(BOARD_READY); return; }
        int done = !strcmp(state, "ok");
        if (!done && strcmp(state, "run")) return;
        for (unsigned i = 0; i < sizeof(stages) / sizeof(stages[0]); ++i) {
            if (!strcmp(stage, stages[i])) {
                p->seen |= (done ? 3u : 1u) << (2 * i);
                break;
            }
        }
    } else if (source == MANAGER) {
        const char *msg = strchr(line, ']');
        if (line[0] == '[' && msg &&
            (starts(msg, "] starting pending release ") || starts(msg, "] starting active release ") ||
             starts(msg, "] starting previous release "))) p->seen |= BIT(SELECTED);
        if (!strcmp(line, "makepad-dso: OK")) p->seen |= BIT(VERIFIED);
    } else if (source == ADC) {
        if (starts(line, "oos-ui hw: calibration: ")) p->seen |= BIT(CALIBRATED);
        if (!strcmp(line, "oos-ui: SCPI on port 5555")) p->seen |= BIT(SCPI_UP);
    } else if (source == RENDERER) {
        if (starts(line, "[hal-linux] backend=Direct ")) p->seen |= BIT(RENDERER_UP);
        if (starts(line, "[hal-direct-gl] /dev/dri/card0 connector card0-DSI-1 CRTC "))
            p->seen |= BIT(PANEL_SELECTED);
    }
}

static void read_events(struct progress *p, enum log_source source) {
    static const char *const paths[] = {
        "/tmp/oos-boot.status", "/tmp/makepad-dso-boot.log",
        "/tmp/makepad-dso-acquire.log", "/tmp/makepad-dso-ui.log"
    };
    struct log_cursor *c = &p->logs[source];
    struct stat st;
    if (stat(paths[source], &st) < 0 || !S_ISREG(st.st_mode)) return;
    if (st.st_ino == c->inode && st.st_size == c->offset) return;
    int fd = open(paths[source], O_RDONLY | O_CLOEXEC | O_NONBLOCK);
    if (fd < 0) return;
    if (fstat(fd, &st) < 0 || !S_ISREG(st.st_mode)) { close(fd); return; }
    if (st.st_ino != c->inode || st.st_size < c->offset)
        *c = (struct log_cursor){.inode = st.st_ino};
    char chunk[2048];
    ssize_t n = pread(fd, chunk, sizeof(chunk), c->offset);
    close(fd);
    if (n <= 0) return;
    c->offset += n;
    for (ssize_t i = 0; i < n; ++i) {
        if (chunk[i] == '\n') {
            if (!c->overlong) {
                c->line[c->used] = 0;
                record_event(p, source, c->line);
            }
            c->used = 0;
            c->overlong = 0;
        } else if (c->used + 1 < sizeof(c->line)) {
            c->line[c->used++] = chunk[i];
        } else {
            c->overlong = 1;
        }
    }
}

static void update_progress(struct progress *p) {
    if (!(p->seen & BIT(BOARD_READY)) && !p->aborted) read_events(p, BOARD);
    if (!(p->seen & BIT(BOARD_READY)) || p->aborted) return;
    if (!(p->seen & BIT(VERIFIED))) read_events(p, MANAGER);
    if (!(p->seen & BIT(SCPI_UP))) read_events(p, ADC);
    if (!(p->seen & BIT(PANEL_SELECTED))) read_events(p, RENDERER);
}

static unsigned fill_width(unsigned seen) {
    return BAR_WIDTH * (unsigned)__builtin_popcount(seen) / (HANDOFF + 1);
}

static void paint_bar(unsigned char *pixels, const struct drm_mode_create_dumb *buf, unsigned fill) {
    unsigned left = (buf->width - BAR_WIDTH) / 2;
    unsigned top = (buf->height + LOGO_H) / 2 + BAR_GAP;
    for (unsigned y = 0; y < BAR_HEIGHT; ++y) {
        uint32_t *row = (uint32_t *)(pixels + (top + y) * buf->pitch) + left;
        for (unsigned x = 0; x < BAR_WIDTH; ++x) {
            unsigned gray = x < fill ? 242 : 49;
            if (y == 0 || y == BAR_HEIGHT - 1) {
                if (x == 0 || x == BAR_WIDTH - 1) gray = gray / 3;
                if (fill && x == fill - 1 && fill < BAR_WIDTH) gray = (gray + 49) / 2;
            }
            row[x] = gray * 0x010101u;
        }
    }
}

static unsigned char *paint_logo(int fd, const struct drm_mode_create_dumb *buf) {
    struct drm_mode_map_dumb map = {.handle = buf->handle};
    if (ioctl(fd, DRM_IOCTL_MODE_MAP_DUMB, &map) < 0) return MAP_FAILED;
    if (buf->pitch < buf->width * 4 || buf->size < (uint64_t)buf->pitch * buf->height) return MAP_FAILED;
    unsigned char *pixels = mmap(NULL, buf->size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, map.offset);
    if (pixels == MAP_FAILED) return MAP_FAILED;
    memset(pixels, 0, buf->size);
    const struct logo_run *run = logo_runs;
    unsigned top = (buf->height - LOGO_H) / 2;
    unsigned left = (buf->width - LOGO_W) / 2;
    for (unsigned y = 0; y < LOGO_H; ++y) {
        uint32_t *row = (uint32_t *)(pixels + (top + y) * buf->pitch) + left;
        for (unsigned x = 0; x < LOGO_W; ++run) {
            uint32_t rgb = (uint32_t)run->r << 16 | (uint32_t)run->g << 8 | run->b;
            for (unsigned i = 0; i < run->count; ++i) row[x++] = rgb;
        }
    }
    paint_bar(pixels, buf, 0);
    return pixels;
}

static int scanout(int fd, unsigned connector, struct drm_mode_crtc saved,
                   const struct drm_mode_create_dumb *buf, unsigned char *pixels) {
    struct progress progress = {0};
    struct drm_mode_fb_cmd fb = {
        .width = buf->width, .height = buf->height, .pitch = buf->pitch,
        .bpp = 32, .depth = 24, .handle = buf->handle
    };
    if (ioctl(fd, DRM_IOCTL_MODE_ADDFB, &fb) < 0) return -1;
    saved.set_connectors_ptr = (uintptr_t)&connector;
    saved.count_connectors = 1;
    struct drm_mode_crtc scan = saved;
    scan.fb_id = fb.fb_id;
    scan.x = 0;
    scan.y = 0;
    if (stopping || ioctl(fd, DRM_IOCTL_MODE_SETCRTC, &scan) < 0) return -1;
    if (ioctl(fd, DRM_IOCTL_DROP_MASTER, 0) < 0) return -1;
    fprintf(stderr, "Makepad boot logo on DSI-1 (fb %u); DRM master released\n", fb.fb_id);

    // Closing the last card descriptor immediately would make fbdev take over
    // again. Keep it open without DRM master while scanning out the logo.
    struct drm_mode_crtc current = {.crtc_id = saved.crtc_id};
    for (;;) {
        if (ioctl(fd, DRM_IOCTL_MODE_GETCRTC, &current) < 0) return -1;
        if (current.fb_id != fb.fb_id) break;
        if (stopping) {
            // Restore the previous console for vendor rollback. If another app
            // already has master, leave its display transaction alone.
            if (ioctl(fd, DRM_IOCTL_SET_MASTER, 0) == 0) {
                if (ioctl(fd, DRM_IOCTL_MODE_GETCRTC, &current) == 0 &&
                    current.fb_id == fb.fb_id && saved.fb_id)
                    (void)ioctl(fd, DRM_IOCTL_MODE_SETCRTC, &saved);
            }
            break;
        }
        unsigned before = progress.seen;
        update_progress(&progress);
        if (progress.seen != before) {
            unsigned fill = fill_width(progress.seen);
            paint_bar(pixels, buf, fill);
            fprintf(stderr, "Boot progress %u/%u px\n", fill, BAR_WIDTH);
        }
        wait_poll();
    }
    // CLOSEFB never disables the successor's plane, even during a concurrent flip.
    struct drm_mode_closefb done = {.fb_id = fb.fb_id};
    return ioctl(fd, DRM_IOCTL_MODE_CLOSEFB, &done);
}

static int present(int fd, unsigned connector, struct drm_mode_crtc saved) {
    struct drm_mode_create_dumb buf = {.width = 1024, .height = 600, .bpp = 32};
    if (ioctl(fd, DRM_IOCTL_MODE_CREATE_DUMB, &buf) < 0) return -1;
    unsigned char *pixels = paint_logo(fd, &buf);
    if (pixels == MAP_FAILED) return -1;
    int result = scanout(fd, connector, saved, &buf, pixels);
    (void)munmap(pixels, buf.size);
    return result;
}

int main(void) {
    signal(SIGTERM, stop);
    signal(SIGINT, stop);
    unsigned char original = TIOCL_GETKMSGREDIRECT;
    int vt = open("/dev/tty2", O_WRONLY | O_NOCTTY | O_CLOEXEC);
    int routed = vt >= 0 && ioctl(vt, TIOCLINUX, &original) == 0 && configure_vt(vt, 2) == 0;
    // Only redirect the virtual-console printk sink while the splash is present.
    // Serial, kmsg and the controlling VT/keyboard modes remain available.
    int fd = -1, result = -1;
    unsigned connector = 0;
    struct drm_mode_crtc saved = {0};
    for (int i = 0; i < 30 && !stopping; ++i) {
        int id = dsi_connector();
        if (id > 0 && fd < 0) fd = open("/dev/dri/card0", O_RDWR | O_CLOEXEC);
        if (fd >= 0 && id > 0 && active_panel(fd, id, &saved) == 0) {
            connector = id;
            break;
        }
        wait_poll();
    }
    if (connector && !stopping && ioctl(fd, DRM_IOCTL_SET_MASTER, 0) == 0)
        result = present(fd, connector, saved);
    if (result < 0 && !stopping) perror("DSI boot splash unavailable");
    if (fd >= 0) close(fd);
    if (routed) (void)configure_vt(vt, original);
    if (vt >= 0) close(vt);
    if (result == 0) fputs("Makepad boot logo released\n", stderr);
    return result == 0 || stopping ? 0 : 1;
}
