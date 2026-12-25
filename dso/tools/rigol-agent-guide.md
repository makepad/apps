# Makepad DSO

The OOS host shell on the bench DHO924S exposes the running app through `dso-boot`. Read the installed developer guide, list the Splash methods, and inspect the current acquisition with these commands.

```sh
dso-boot eval --guide
dso-boot eval --api
dso-boot eval 'mod.dso.status()'
```

To start a custom panel, save the output of `dso-boot eval --example voltage` as `my-meter.splash` on your computer. Edit it, then run `ssh root@SCOPE dso-boot eval < my-meter.splash`. Inspect the live panel with `ssh root@SCOPE dso-boot eval --screenshot > preview.png`. Use `dso-boot eval --restore-ui` to restore the supplied layout. The example reads CH1 and preserves the acquisition and generator settings. Check the owner's bench connections before driving AFG OUT.

Firmware built with the current packaging scripts also includes the shorter `dso guide`, `dso api`, `dso status`, and `dso new my-meter` commands. The latter creates a persistent project under `/oos/makepad-dso/projects/`. For installation, startup, and recovery, see the [DHO924S runbook](../RIGOL.md).

## Use the scope from Makepad Remote

Open Makepad DSO on the Mac and connect it to the Rigol. Pair the Mac once using the steps below. The `dso` service on the running Mac app uses that pairing to address the connected instrument. A local agent can inspect the available tools and their argument schemas using the same commands it uses for other Makepad apps. Substitute the app’s PID for `PID`.

```sh
makepad-remote app PID tools
makepad-remote app PID call dso.status '{"path":"time_div"}'
makepad-remote app PID call dso.waveform '{"channel":1,"start":0,"count":16}'
```

The unified CLI accepts the same requests with `makepad inspect PID tools` and `makepad inspect PID call dso.status '{}'`. For an MCP client, launch `makepad-remote mcp PID` and discover `dso__status` with `tools/list`. The PID changes when the app restarts.

The timebase is in seconds per division. The waveform tool returns a page of calibrated samples. For continuous acquisition use the stream command below. The tool list follows the connection. A stream-only viewer can inspect the data it receives. The paired instrument also exposes acquisition settings, named instrument calls, and live Splash evaluation.

## Control from a PC over HTTPS

On the PC run `python3 dso/tools/dso-ai.py pair`. It finds the scope (or takes its address) and shows a 6-digit code. Compare it with the code on the scope and tap **Allow** there. The client pins the scope’s TLS certificate and saves a private credential file for subsequent calls. [SCOPE-AGENTS.md](../SCOPE-AGENTS.md) has the QR, manual-key and security-phrase alternatives and a guide for coding agents.

```sh
python3 dso/tools/dso-ai.py api
python3 dso/tools/dso-ai.py status
python3 dso/tools/dso-ai.py call channel_render_mode '[1,"spectrum_flyout"]'
python3 dso/tools/dso-ai.py eval 'mod.dso.status().channels.ch1'
python3 dso/tools/dso-ai.py eval < my-meter.splash
python3 dso/tools/dso-ai.py waveform 1 --raw
python3 dso/tools/dso-ai.py screenshot > panel.png
python3 dso/tools/dso-ai.py stream > acquisition.dso
```

The command list includes HTTP routes and wire formats for other clients. **System → Remote** lists paired devices. **Revoke** removes one device and ends its streams; **Revoke All** removes every device and the manual key.

## Rigol development worker

A provisioned worker runs its native ARM toolchain, DevHub, AI Hub and Makepad WM under the `rigol` user in `/mnt/makepad-node/rootfs`. The worker starts with the instrument when `/oos/makepad-dso/node.enabled` is present. The private desktop has its own Wayland socket, Mali GLES context and Desk Link service on port 8790. Connect the Mac Desk Link viewer to the scope’s Ethernet address. The dock offers Terminal, Files, Calculator, Notes, Image Viewer and Task Manager when installed. Files browses the worker’s home directory. Double-click a PNG or JPEG there to open Image Viewer. Notes keeps its notebooks in the worker user’s app storage. Task Manager reads the Linux process table. The LCD, acquisition and instrument control API stay live while a viewer watches the virtual desktop. Both displays share the Mali GPU, so their frame rates can fall when both are drawing.

The Rigol worker keeps its Desk Link configuration in `~/.makepad/offscreen/wm/desk-link.conf`. Set `codec = jpeg` for the installed Hantro encoder and `fps = 30` for a 30 fps ceiling. The viewer’s **arrived** and **presented** rates show the actual throughput under motion. The WM log reports graphics completion, encoder time and socket write time separately. The capture path uses two DMA buffers, allowing rendering and hardware encoding to overlap.

DevHub lists the scope worker as `<scope-worker>`. Pin jobs with `--node <scope-worker> --pin-why "Exercise Panfrost GLES 3.1 on ARM"`. Use it for native AArch64 builds, GLES 3.1 shader correctness, frame pacing and hardware JPEG on a six-core RK3399 with a Mali-T860. Its Android-class GPU runs the Linux Mesa/Panfrost driver. Android and Vulkan behavior need their own test targets.

For a GPU measurement without the virtual desktop, first close its apps, disable its `~/.makepad/devhub/offscreen.enabled` switch and stop its WM. The supervisor starts it again when the switch returns. In a DevHub job pinned to this device, use `/opt/makepad/bin/rigol-gpu-run PROGRAM [ARG ...]`. The wrapper excludes the virtual desktop and other worker GPU jobs while the instrument keeps drawing. Record the active scope view with timing results. Install the wrapper executable and Python 3 in the worker. CPU-only jobs run directly.

The native GLES probe in `dso/tools/rigol-gles-probe.c` builds with `cc -O2 rigol-gles-probe.c -o rigol-gles-probe -lEGL -lGLESv2`. It renders thirty full-HD frames and verifies the driver and readback pixel. Desk Link reports frames per second on the receiving machine; a static desktop can legitimately report zero.

Build the ARM64 binaries for `makepad-app-terminal`, `makepad-app-files`, `makepad-app-calculator`, `makepad-app-notes`, `makepad-app-image` and `makepad-app-task` with `MAKEPAD_PACKAGE_DIR=resources`. Use `--no-default-features` and enable `standalone` for Files, Calculator and Notes. Run `python3 dso/tools/rigol-pack-desktop.py /path/to/arm64/binaries desktop.tgz` from the `apps/apps` checkout and extract the archive under `/opt/makepad` in the worker. To package additions individually, pass `--apps calculator notes image task`. The archive includes shared fonts, app icons, and a resource map beside each executable. Install the WM and its own resource map beside those binaries, and install `rigol-run-offscreen.sh` as `bin/run-offscreen`.

The **Makepad DSO** launcher opens a Wayland window from the active instrument release. Its waveform stream, synchronized views and typed instrument controls are available only inside the worker. Closing this window leaves physical acquisition running. The boot helper republishes the current release and sockets when the instrument UI restarts. The application uses the compositor’s existing Wayland display and the shared worker font package.

Put the Rust toolchain’s executables on the login shell’s PATH as well as DevHub’s service PATH.

Plug a monitor into HDMI to see the same windows, launcher and pointer as Desk Link. Open **Makepad DSO** in the launcher to put the scope on the monitor alongside Terminal or other apps. An external USB keyboard and mouse control the desktop while HDMI is active. The instrument touchscreen and front-panel controls continue to operate the physical scope. Switching away from the Rigol in the Mac viewer stops JPEG capture when it has no other subscriber. The HDMI desktop continues to update.

On the DHO924S the physical DSO owns the internal DSI display and leases the HDMI connector and its display controller to worker UID 1701. The monitor must advertise a progressive 1920 × 1080 mode at up to 60 Hz. Unplugging it releases the lease and leaves desktop applications open.

Open **Display** in the desktop’s top bar to see the HDMI connector, the monitor name from its EDID when available, and the resolution and refresh rate currently driving it. The refresh rate describes the HDMI signal. Desk Link reports its streaming frame rate separately.

With Screen Sync enabled, the worker can use the completed image of the public scope viewport. Opening physical settings revokes the image stream. The worker window keeps its own restricted controls. The physical app shares three read-only XR24 scratch buffers over a local, credential-checked socket. The worker returns each buffer after its GPU and display controller have both finished with it.

The HDMI bridge supports a three-buffer XR24 desktop and an optional AR24 desktop with a transparent scope viewport. In the latter mode the display controller scales the scope image on a separate plane behind the desktop. To verify the on-screen rate, count changing plot pixels through the transparent area and inspect both planes. The primary framebuffer can stay still while the scope image updates underneath it.

Build the scanout bridge against libdrm development headers in the ARM worker and install it under the WM's private prefix.

```sh
cc -O2 -Wall -Wextra -Werror -shared -fPIC -I/usr/include/libdrm rigol-hdmi.c \
    -ldrm -Wl,-soname,libmakepad_hdmi.so.1 -o libmakepad_hdmi.so.1
install -m 755 libmakepad_hdmi.so.1 /opt/makepad/lib/libmakepad_hdmi.so.1
```
