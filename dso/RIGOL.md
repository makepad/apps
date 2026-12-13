# Makepad DSO on the Rigol DHO924S

The scope boots from its internal SD card. The Rockchip loader starts an OOS Linux image, OOS brings up the board, and Makepad DSO takes over the 1024 × 600 LCD. The Linux runtime, application releases and optional desktop worker all live on that card. The bench unit was checked with USB storage disconnected. A normal app update needs only SSH and the three ARM64 binaries.

## Identify the running stack

From the Mac, SSH as the instrument owner (`ssh root@scope-host`). These read-only commands run in the OOS host shell:

```sh
cat /etc/oos-build
uname -rm
oos-update status
dso-boot status
dso-boot eval 'mod.dso.status().connected'
dso-boot eval 'mod.dso.status().hardware_fps'
printf '*IDN?;:SYST:STAT?\n' | timeout 3 nc -w 2 127.0.0.1 5555
```

`oos-update status` identifies the kernel/initramfs in recovery, its rollback image, the next power-on target, trial status and persistence mode. `dso-boot status` identifies the application release. A successful running release has matching `active` and `running` names and empty `pending` and `trial`. The SCPI response identifies the acquisition service and contains its `hw frames` counter. Calling the query twice while acquiring distinguishes live hardware from a responsive but stationary display.

On the bench DHO924S on 2026-11-24, the confirmed firmware was `20261122-114410 Makepad-DSO kernel 6.12.115+`, AArch64, with `OOSK`, `persist` and no firmware trial. The physical app was release `dso-b7838b1dcede033c`, with `dso-82fbfc87070c5ec3` recorded as previous. The acquisition service identified itself as `oos-ui 0.1.14`. The host provides `/bin/dso-boot`. The shorter `dso` command is included by the current firmware builder and is absent from this installed initramfs.

| Layer | Implementation and ownership |
| --- | --- |
| Loader, FPGA and factory image | Rigol/Rockchip. OOS loads the existing FPGA image from flash, brings up PCIe/XDMA and reads the unit’s calibration. The factory Android system remains bootable. |
| OS and acquisition | Upstream OOS v0.1.14 provides the board support, Linux boot and updater. Our separately built GPL acquisition companion runs as root with `oos-ui --serve --hw --afe`. It owns the FPGA/ADC interface, including `/dev/xdma0_*`, and serves raw TCP SCPI on port 5555. Its matching source archive lives alongside its executable. [OOS source at v0.1.14](https://github.com/dekajoule/oos/tree/v0.1.14) |
| Physical app | The `makepad/apps` repository contains `dso/`. Rust reads calibrated waveforms and acquisition metadata over SCPI at `127.0.0.1:5555`. Splash defines the interface. Makepad uses KMS/GBM/EGL/GLES on `DSI-1`, the FocalTech touchscreen through evdev, and the front-panel controls and LEDs through `/dev/ttyS0`. [Capture implementation](src/capture.rs) · [Application and control guide](README.md) |
| Desktop | The same Makepad DSO app can run on the Mac as a data viewer. The optional on-instrument Debian worker runs a separate WM and a restricted DSO window, available over HDMI and Mac Desk Link. Acquisition continues on the physical instrument. [Worker and display guide](tools/rigol-agent-guide.md#rigol-development-worker) |

## Internal storage

The DHO924S uses a Rockchip parameter table. Linux exposes only the OOS settings area as `mmcblk0p1`. OOS addresses other regions by sector or mounts them through a loop device. These are the observed 512-byte sector addresses on this unit. The installer and `dso-storage` validate the board and layout.

| Internal card area | Start LBA | What lives there |
| --- | ---: | --- |
| `boot` | 122880 | Factory Android boot ramdisk. The loader examines its first four bytes when selecting the next boot. `KRNL` selects factory Android and `OOSK` selects the recovery image. |
| `recovery` | 188416 | 64 MiB slot holding the bootable OOS/Makepad kernel and initramfs. Linux starts with its root filesystem in RAM. |
| `backup` | 319488 | First 32 MiB hold the factory boot ramdisk copy. The following 64 MiB at LBA 385024 hold the previous OOS firmware. |
| `oosdata` | 516096 | Final 16 MiB of `backup`. Mounted read/write at `/oos` using the ext4 driver. Holds firmware state under `/oos/update`, SSH state under `/oos/ssh`, DSO release selection/preferences under `/oos/makepad-dso`, and OOS setups/calibration. |
| Rigol filesystem | 5047360 | Mounted read-only at `/rigol`, backed by the card through a loop device. |
| Android `userdata` | 6299648 | Existing ext4 filesystem at byte offset 3225419776. Mounted normally read-only at `/mnt/makepad-data`. The `makepad-dso/runtime` and `makepad-dso/releases/<name>` directories are the installed DSO payload. The worker has a separate writable bind of just `makepad-node` at `/mnt/makepad-node`. |

The supervisor bind-mounts the runtime at `/tmp/makepad-runtime` and the selected release at `/tmp/makepad-runtime/opt/makepad-dso`. The runtime’s `tmp` is temporary. The active companion and its corresponding source are at `/tmp/makepad-runtime/opt/oos-free-run/{oos-ui,source.tar.gz}`. To check actual mounts and the executable after a reboot:

```sh
cat /etc/oos-board
cat /proc/partitions
awk '$5=="/oos" || $5=="/rigol" || $5=="/mnt/makepad-data" || $5=="/mnt/makepad-node" || $5=="/tmp/makepad-runtime" || $5=="/tmp/makepad-runtime/opt/makepad-dso" {print $4,$5,$6}' /proc/self/mountinfo
readlink -f /proc/$(pidof makepad-dso)/exe
```

## First installation from factory Android

1. Obtain the matching upstream DHO800/DHO900 `DHO800_DHO900_OOS_Install.GEL` and its published `SHA256SUMS`. The Makepad image recipe below targets OOS v0.1.14 and checks the exact base image. On a FAT32 USB stick with at least 200 MiB free, put the verified GEL and an empty `oos-dry-run.txt` at the top level. [v0.1.14 release](https://github.com/dekajoule/oos/releases/tag/v0.1.14) · [Upstream USB installation](https://github.com/dekajoule/oos/wiki/Installation#from-a-usb-stick)
2. Boot factory Android, insert the stick in the front port and select the GEL under **Storage → Upgrade**. Inspect the last run of `oos-install.log` on a computer. The dry run must succeed with exit code 0. Preserve the **entire per-instrument `OOS-rescue` folder**, including calibration and the factory recovery image, off the stick before the write.
3. Remove only `oos-dry-run.txt`, repeat **Storage → Upgrade**, and check the latest log for `OOS selected for the next power-on` and exit code 0. Power off at the mains, wait 30 seconds and power on. Upstream OOS starts in one-shot mode. To keep using OOS between provisioning steps, select **System → Boot mode → Persist** and let startup finish. Enable SSH under OOS **System → Network → Remote services**, allow the provisioning Mac, and authorize its public key. Verify `ssh root@scope-host` before continuing. [Upstream networking](https://github.com/dekajoule/oos/blob/v0.1.14/docs/network.md)
4. Supply a prepared Makepad USB SDK, an ARM app release and the signed Makepad firmware. The upstream GEL installs OOS alone. The SDK image, the bench recovery GEL, firmware packages, Debian worker rootfs, cross sysroot and per-unit rescue files are separate artifacts outside this repository.

### Provision the Makepad runtime

Run the host-side scripts from `dso/tools/` on OOS as root. The prepared FAT32 stick must contain `makepad-rigol-sdk/sdk.ext2`. `mount-sdk.sh` checks that exact file and mounts it at `/tmp/makepad-rigol-sdk`. The image supplies the Debian ARM64 libraries (including Mesa/Panfrost, GBM, EGL and libinput), Makepad widget resources at `/src/makepad/widgets/resources`, the companion and matching GPL source at `/opt/oos-free-run/`, and the three release binaries and `resources/instrument.splash` at `/opt/makepad-dso/`. The developer SDK also has Rust at `/opt/rust/bin`. [SDK mount checks](tools/mount-sdk.sh) · [Runtime staging manifest](tools/stage-rigol-runtime.sh)

On first provisioning, copy the tracked `dso-storage` helper alongside the staging scripts on a filesystem visible to the OOS shell. Use its `identify` operation on the target’s own card. After confirming the stock layout and a writable `/oos`, register that value in `/oos/makepad-dso/data.uuid` once. The mount helper compares geometry, filesystem magic and UUID before use. A mismatch on an already provisioned scope is cause to inspect the card and its backup. Run the following as a script with the three helpers in the current directory so that the exit trap restores the release mount to read-only.

```sh
set -eu
sh ./mount-sdk.sh
uuid=$(sh ./dso-storage identify)
test "${#uuid}" -eq 32
mkdir -p /oos/makepad-dso
if test -e /oos/makepad-dso/data.uuid; then
    test "$(cat /oos/makepad-dso/data.uuid)" = "$uuid"
else
    (umask 077; set -C; printf '%s\n' "$uuid" > /oos/makepad-dso/data.uuid)
fi
sh ./dso-storage writable
trap 'sh ./dso-storage readonly' EXIT
sh ./stage-rigol-runtime.sh initial
sync
```

The staging script checks the executable ABI, shared resources and SHA-256 manifests and publishes the runtime and named release. It leaves boot selection to the operator. A USB-only evaluation can use the temporary `rigol-session.sh` launcher and return to OOS with its `stop` command. [USB session instructions](README.md#run-and-connect)

With the ordinary OOS UI running, supply the signed `makepad-dso.oosupd` to the OOS updater. In the host shell, use `oos-update verify FILE.oosupd`, then `oos-update install FILE.oosupd` to review the plan. `oos-update install FILE.oosupd --execute` starts the firmware installation. It can restart by kexec and interrupt SSH. Wait for the updater’s completion message before the physical power cycle. After cold boot, confirm the intended `running` build, persistence and successful firmware trial using `oos-update status`. The Makepad supervisor is now present. Run `dso-boot try initial` to queue and enable the staged app. Power-cycle, then check both status commands and a live SCPI query. The USB SDK can be removed. [Upstream updater behavior](https://github.com/dekajoule/oos/blob/v0.1.14/docs/update.md)

## Build and update a working instrument

Build the Makepad release from the matched framework workspace and its `apps/apps` checkout. For a native ARM64 GNU/Linux build job with runtime-compatible libraries, run `MAKEPAD_PACKAGE_DIR=/opt/makepad-dso/resources cargo build --release -p makepad-dso --bins`. The bench DevHub cross-build embeds that same resource path and targets `aarch64-unknown-linux-gnu` using a matching Rust sysroot, C linker and target libraries. These compile-time inputs are separate from the staged runtime. The Mac binary and optional desktop-worker apps have their own resource mappings. Build the acquisition companion separately from OOS v0.1.14 with the Free Run acquisition changes applied (GPL, not distributed in this repository), using `cargo build --locked --release --target aarch64-unknown-linux-musl` in upstream `ui/`. Keep its matching source archive with the binary. A routine app upload replaces only the app release. [Build notes](README.md#run-and-connect) · [Workspace build policy](../../../AGENTS.md)

From the `apps/apps` checkout on the Mac:

```sh
python3 dso/tools/upload-rigol-release.py root@scope-host /path/to/arm64-release
ssh root@scope-host dso-boot status
```

The uploader checks the architecture of `makepad-dso`, `dsoctl` and `dso-stream`, includes `dso/src/instrument.splash` (or `--splash FILE`), verifies the manifest on the unit and queues a release named from its contents. At the next startup the supervisor tries it, checks real acquisition, first DSI scanout and a responsive Splash API, and requires 20 seconds of healthy operation for a trial release. Confirm `running` after power-on. Previous releases remain on internal storage. [Uploader](tools/upload-rigol-release.py) · [Release supervisor](tools/dso-boot)

### Firmware build inputs and retained artifacts

For changes to early boot, build a firmware package. From the `apps/apps` checkout, supply the OOS v0.1.14 checkout, its host-built `oos-update`, a static AArch64 compiler with Linux DRM headers, and the exact original OOS recovery image required by the packer (47,085,568 bytes, SHA-256 `c836ae229ae8e524c775adfa45c5f87a4617627eecff40b99acc189c9ed65150`). The firmware builder preserves the kernel and checks image structure, rewrites the initramfs and optionally the panel-console boot argument, then verifies the signed output. A fixed UTC build stamp lets the same inputs be reproduced. Use a new stamp for a new release.

```sh
mkdir -p "$OUT"
CC=aarch64-linux-gnu-gcc python3 dso/tools/build-rigol-splash.py "$OUT/dso-splash"
python3 dso/tools/build-rigol-boot.py --oos-source "$OOS_SOURCE" --original "$ORIGINAL_IMG" \
    --dso-boot dso/tools/dso-boot --dso-storage dso/tools/dso-storage \
    --dso-boot-retries dso/tools/dso-boot-retries --dso-splash "$OUT/dso-splash" \
    --oos-update "$HOST_OOS_UPDATE" --stamp "$UTC_BUILD_STAMP" --output-dir "$OUT"
```

The outputs are `makepad-dso.img` and `makepad-dso.oosupd`. Use `--image-only` when packaging separately. For a factory-menu GEL, upstream `boot/build-gel.py` expects the prepared signed package at `boot/out/oos-dev.oosupd` and an AArch64-musl build of `oos-update` under upstream `fpgad/target/`. The GEL contains that updater and the firmware package. Runtime libraries, app releases, worker system and per-unit settings require separate provisioning. [Firmware builder](tools/build-rigol-boot.py) · [Upstream GEL builder](https://github.com/dekajoule/oos/blob/v0.1.14/boot/build-gel.py)

The bench workspace retained the following files under its **untracked** `local/rigol-boot/`. These identify this installation and are useful when restoring it. Building current source produces a new firmware revision.

| Retained artifact | Verified contents |
| --- | --- |
| `original.img` | Pinned base image above. This is an OOS image. The factory Android recovery backup belongs to the individual unit’s `OOS-rescue` set. |
| `cold-panel/makepad-dso.img` and `cold-panel/makepad-dso.oosupd` | Confirmed `20261122-114410` firmware. SHA-256 of the image is `ec17484657e1927429050d48ba8bad55b3b530e89eff7497bf8bbd59636c9998`. SHA-256 of the signed package is `36d93117a7d838aab73a5b3166e12c3578320c52303f70eef1127d603737d8be`. |
| `progress/makepad-dso.img` | Previous firmware `20261122-111147`, verified against the installed rollback image. |
| `DHO800_DHO900_OOS_Makepad_Recovery.GEL` | The embedded package identifies itself as the **older** `20261121-194440` build. On a card with a valid newer image, the normal installer can simply reselect it. A forced reinstall would write the older build. |

## Cold boot and recovery

**Factory versus OOS.** `oos-update status` shows the on-card selector. In upstream one-shot mode OOS disarms itself early. In persist mode the watcher re-arms OOS after a healthy startup. In the confirmed Makepad firmware, ordinary boots with valid matching metadata and a healthy receipt use a three-attempt policy. Attempts one and two keep OOS selected. On entry to attempt three, the boot script selects factory Android as the fallback for the *following* power-on and continues the present Makepad boot. If board bring-up, the configured UI and the firmware watcher succeed, it re-arms OOS and clears the count. A new firmware trial, missing/mismatched metadata, or a missing initial receipt uses the upstream one-shot path. The counter runs in early userspace. A kernel hang before it runs cannot be counted and can require recovery with the internal card in a reader. The Makepad logo also starts in userspace. [Retry implementation](tools/dso-boot-retries) · [Upstream stock recovery procedure](https://github.com/dekajoule/oos/wiki/Installation#after-the-install)

**Makepad versus the OOS UI.** Within OOS, `dso-boot` tries pending, active, then previous releases, quarantining interrupted trials and failed apps. If it exhausts them, the original OOS UI handles the display. The following commands change next-start selection. The SSH service starts independently.

| Desired next startup | Command in the OOS root shell |
| --- | --- |
| Previous confirmed Makepad app | `dso-boot rollback` |
| A verified release, including an explicit retry | `dso-boot try RELEASE_NAME` |
| Original OOS screen for diagnosis or firmware maintenance | `dso-boot stock` |
| Re-enable the selected Makepad app | `dso-boot enable` |
| Previous OOS firmware image | Inspect `oos-update status` and the plan with `oos-update rollback`. To restore it, use `oos-update rollback --execute`, then power-cycle. |

If factory Android is already running, use its **Storage → Upgrade** screen and the verified USB installer. Preserve the rescue folder and leave both `oos-dry-run.txt` and `oos-reinstall.txt` off the stick for normal reselection. Read the latest `oos-install.log` to see which image was retained or written. A GEL can restore boot selection while the separate internal app/runtime still needs repair. To deliberately return to factory Android from OOS, select **System → Boot mode → One-shot** in the original OOS interface, then power-cycle. For restoring the original recovery partition itself, use the saved rescue set and the upstream card-reader procedure. A firmware update that replaces the Makepad initramfs with plain OOS restores the OOS supervisor. Use the signed Makepad package to restore Makepad boot support.

## SSH, AI and the optional desktop worker

The Mac logs in to OOS with `ssh root@scope-host`. OOS runs Dropbear on port 22 and retains authorized public keys under `/oos/ssh/`. The physical **System → Network & SSH** page controls network access and PC pairing. Read the installed Splash guide with `dso-boot eval --guide` and the API with `dso-boot eval --api`. `ssh -T root@scope-host 'dso-boot eval' < panel.splash` loads a panel. `dso-boot stream --channels` emits binary waveform records for a data client. For paired HTTPS, Makepad Remote tool discovery/calls and stream formats, see the [instrument agent guide](tools/rigol-agent-guide.md) and [waveform protocol](STREAM.md).

A provisioned worker is a **separate Debian 13 arm64 chroot** at `/mnt/makepad-node/rootfs`. Its `rigol` account (UID/GID 1701, GPU group 1702) runs DevHub, AI Hub and the offscreen WM. Provision the Debian rootfs, Rust under `/opt/rust`, Mesa/GLES, the WM, its helpers, application binaries/resources under `/opt/makepad`, and the worker’s own fleet configuration before enabling it. `/oos/makepad-dso/node.enabled` enables bootstrap and the worker’s `~/.makepad/devhub/offscreen.enabled` enables the WM. The host-side DSO admin helper invokes the mount/start scripts. Installing the DSO app alone supplies neither the worker rootfs nor its identity. [Worker setup and app packaging](tools/rigol-agent-guide.md#rigol-development-worker) · [Node mount](tools/rigol-node-mount.sh) · [Worker supervisor](tools/rigol-node-services.sh)

Desk Link connects to the worker’s WM on port 8790 and HDMI shows the same desktop. The `dso-viewer` window gets the active release, waveform stream, synchronized screen state and scoped instrument controls through `/run/makepad-instrument` inside the worker. DevHub node `<scope-worker>` discovers this worker account’s apps. The physical app’s standard Makepad Remote endpoint belongs to root in the instrument runtime. Use the paired Mac DSO service or an owner SSH session for the physical endpoint. Credentials, per-unit calibration, and fleet identities are provisioned independently of app releases. [Worker-to-instrument interface](tools/rigol-window-mount.sh) · [Makepad Remote access](tools/rigol-agent-guide.md#use-the-scope-from-makepad-remote)

To inspect the **physical** app from the Mac using its standard tool interface, use its root-owned Unix socket through an SSH tunnel. Run in a Mac shell with the existing owner login. The command sequence prints the path for the second terminal, and Ctrl-C closes the tunnel. Rediscover the PID after an app restart.

```sh
host=root@scope-host
p=$(ssh -o BatchMode=yes "$host" 'pidof makepad-dso')
d=$(mktemp -d /tmp/dso-tools.XXXXXX)
printf '%s\n' "$d/scope.sock"
ssh -NT -o BatchMode=yes -o ExitOnForwardFailure=yes \
    -L "$d/scope.sock:/tmp/makepad-runtime/tmp/makepad-0/makepad-remote-$p.sock" "$host"
```

In the second terminal, set `s` to the printed path. `makepad-remote app "$s" tools` lists the live service. `makepad-remote app "$s" call dso.status '{"path":"time_div"}'` reads the physical timebase. `makepad-remote mcp "$s" --no-builtins` serves these app tools over standard MCP on stdin/stdout. Local `makepad inspect PID tools` targets a Mac app owned by that account. `makepad devhub inspect <scope-worker>/WORKER_PID --read-only tools` inspects the worker app identified by `makepad devhub ls <scope-worker>`.

## Logs to collect before a power cycle

| Question | Read on OOS |
| --- | --- |
| Did the board/FPGA and firmware finish starting? | `/tmp/oos-boot.status`, `/tmp/oos-cold.log`, `/tmp/oos-update.log`, `/tmp/dso-boot-retries.log`. The final field of `/oos/makepad-dso/boot-attempts` is the persisted count. |
| Which app was selected, did it acquire data, and did the LCD light up? | `dso-boot status`, `/tmp/makepad-dso-boot.log`, `/tmp/makepad-dso-acquire.log`, `/tmp/makepad-dso-ui.log`, `/tmp/dso-splash.log`. |
| Why is the instrument unreachable? | From an available OOS shell, inspect `/tmp/oos-net.log` and `/tmp/oos-ssh.log`. From factory Android, check the stick’s `oos-install.log`. |
| Is the desktop worker running? | Under `/mnt/makepad-node/rootfs/home/rigol/.makepad/devhub/`, read `devhub.log`, `aihub.log` and `offscreen.log` (and their `.previous.log` files). |
