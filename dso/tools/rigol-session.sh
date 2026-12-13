#!/bin/sh
# Run on OOS. The acquisition service keeps ownership of the ADC. Makepad owns KMS and the panel UART.
set -eu
root=${DSO_ROOT:-/tmp/makepad-rigol-sdk}
app=${DSO_APP:-/opt/makepad-dso/makepad-dso}
state=/tmp/makepad-dso.session

alive() {
    [ -n "$1" ] && kill -0 "$1" 2>/dev/null && ! grep -q '^State:[[:space:]]*Z' "/proc/$1/status"
}
query() { printf '%s\n' "$1" | timeout 3 nc -w 2 127.0.0.1 5555 | head -1; }
restore_settings() {
    [ -s "$state/settings.scpi" ] || return 0
    while IFS= read -r commands; do
        query "$commands;:TRIG:STAT?" >/dev/null
    done < "$state/settings.scpi"
}
save_group() {
    reply=$(query "$1")
    [ -n "$reply" ] || return 1
    printf '%s\n' "$reply" | awk -F';' -v req="$1" '
      { n=split(req, keys, ";"); if(NF != n) exit 1
        for(i=1;i<=n;i++) {
          sub(/\?$/, "",keys[i]); gsub(/\r/,"",$i)
          if($i !~ /^[-+0-9.eE]+$/ && $i !~ /^(ON|OFF|AC|DC|GND|DC50|CHAN[1-4]|D[0-9]+|R[0-9]+|POS|NEG|RFAL)$/) exit 1
          out=out (i>1?";":"") keys[i] " " $i
        }
        print out
      }' >> "$state/settings.scpi"
}
save_settings() {
    for n in 1 2 3 4; do
        save_group ":CHAN$n:DISP?;:CHAN$n:PROB?;:CHAN$n:COUP?;:CHAN$n:SCAL?;:CHAN$n:OFFS?" || return 1
    done
    save_group ':TIM:SCAL?;:TIM:OFFS?;:TRIG:EDGE:SOUR?;:TRIG:EDGE:LEV?;:TRIG:EDGE:SLOP?' || return 1
    sweep_state=$(query ':TRIG:SWE?;:TRIG:STAT?' | tr -d '\r')
    sweep=${sweep_state%;*}
    case "$sweep" in AUTO|NORM|SING|FREE) ;; *) return 1;; esac
    case "${sweep_state#*;}" in
        STOP) commands=":STOP;:TRIG:SWE $sweep" ;;
        TD|WAIT|AUTO) if [ "$sweep" = SING ]; then commands=:SING; else commands=":TRIG:SWE $sweep;:RUN"; fi ;;
        *) return 1 ;;
    esac
    printf '%s\n' "$commands" >> "$state/settings.scpi"
}
restore() {
    trap - EXIT HUP INT TERM
    if alive "$app_pid"; then kill -TERM "$app_pid" 2>/dev/null || :; wait "$app_pid" 2>/dev/null || :; fi
    if alive "$adc"; then kill -TERM "$adc" 2>/dev/null || :; wait "$adc" 2>/dev/null || :; fi
    if [ -n "$tty_mode" ]; then stty -F /dev/ttyS0 "$tty_mode" || :; fi
    if [ -n "$supervisor" ]; then
        kill -CONT "$supervisor" 2>/dev/null || :
        for i in 1 2 3 4 5 6 7 8; do
            if query '*IDN?' | grep -q '^OOS,'; then restore_settings; break; fi
            sleep 1
        done
    fi
    rm -f "$state/pid" "$state/settings.scpi" "$state/root"
    rmdir "$state" 2>/dev/null || :
}

case "${1:-start}" in
  stop)
    [ -f "$state/pid" ] || { echo "No Makepad DSO session"; exit 0; }
    pid=$(cat "$state/pid")
    case "$pid" in ''|*[!0-9]*) exit 1;; esac
    tr '\000' ' ' < "/proc/$pid/cmdline" | grep -q 'rigol-session.sh' || { echo "Session PID changed"; exit 1; }
    kill -TERM "$pid"
    exit ;;
  eval|stream)
    action=$1; shift
    [ -r "$state/root" ] && root=$(cat "$state/root")
    tool=dsoctl; [ "$action" = eval ] || tool=dso-stream
    exec chroot "$root" "/opt/makepad-dso/$tool" "$@" ;;
  status)
    if [ -f "$state/pid" ]; then echo "DSO session $(cat "$state/pid")"; else echo 'OOS session'; fi
    exit ;;
  start) ;;
  *) echo "Use start, stop, status, eval, or stream" >&2; exit 2 ;;
esac

[ -x "$root$app" ] && [ -r /dev/xdma0_bypass ] && [ -r /dev/ttyS0 ] || { echo "Missing DSO binary or Rigol hardware" >&2; exit 1; }
old=$(for candidate in $(pidof oos-ui); do if alive "$candidate"; then echo "$candidate"; fi; done)
case "$old" in ''|*' '*) echo "Expected a single OOS display app" >&2; exit 1;; esac
parent=$(awk '/^PPid:/{print $2}' "/proc/$old/status")
tr '\000' ' ' < "/proc/$parent/cmdline" | grep -qF 'while [ ! -e /tmp/oos-ui.off ]; do /bin/oos-ui' || { echo "Unrecognized OOS supervisor" >&2; exit 1; }
umask 077
mkdir "$state" || { echo "A DSO session is already active" >&2; exit 1; }
printf '%s\n' "$$" > "$state/pid"
printf '%s\n' "$root" > "$state/root"
supervisor= adc= app_pid= tty_mode=
trap restore EXIT
trap 'exit 143' HUP INT TERM
save_settings || { echo "Could not snapshot instrument settings" >&2; exit 1; }
tty_mode=$(stty -F /dev/ttyS0 -g)
kill -STOP "$parent"
supervisor=$parent
kill -TERM "$old"
for i in 1 2 3 4 5 6 7 8; do alive "$old" || break; sleep 1; done
alive "$old" && { echo 'OOS did not release the ADC/display' >&2; exit 1; }

# source(&args) chooses Source::Hw before the upstream --serve branch skips DRM/input.
# Do not start a second acquisition worker while the original app is alive.
acquire=/bin/oos-ui
# The optional GPL companion is OOS v0.1.14 built separately from its own source.
if [ -x "$root/opt/oos-free-run/oos-ui" ]; then acquire="$root/opt/oos-free-run/oos-ui"; fi
"$acquire" --serve --hw --afe >> /tmp/makepad-dso-acquire.log 2>&1 &
adc=$!
for i in 1 2 3 4 5 6 7 8; do
    alive "$adc" || { echo "OOS acquisition failed to start" >&2; exit 1; }
    query ':SYST:STAT?' | grep -qi 'hw frames' && break
    sleep 1
done
query ':SYST:STAT?' | grep -qi 'hw frames' || { echo "Live hardware acquisition unavailable" >&2; exit 1; }
restore_settings
stty -F /dev/ttyS0 1500000 raw -echo min 1 time 0
mkdir -p "$root/tmp/dso-home"
chroot "$root" /usr/bin/env HOME=/tmp/dso-home MAKEPAD=linux_direct MAKEPAD_HAL_BACKEND=gl MAKEPAD_DRM_DEVICE=/dev/dri/card0 MAKEPAD_DRM_CONNECTOR=DSI-1 MAKEPAD_DSO_ADDR=127.0.0.1:5555 MAKEPAD_DSO_PANEL=/dev/ttyS0 MAKEPAD_DSO_LEDS=/dev/ttyS0 "$app" --remote >> /tmp/makepad-dso-ui.log 2>&1 &
app_pid=$!
wait "$app_pid"
