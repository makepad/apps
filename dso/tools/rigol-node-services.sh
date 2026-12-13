#!/bin/sh
# Called after dropping privileges. Each daemon recovers independently. A
# repeated invocation (including a DSO update) leaves the live workers alone.
set -eu
cd "$HOME"
state="$HOME/.makepad/devhub"
mkdir -p "$state" "$XDG_RUNTIME_DIR"
chmod 700 "$state" "$XDG_RUNTIME_DIR"
if [ "${1:-}" != supervise ]; then
    exec flock -n "$XDG_RUNTIME_DIR/node-services.lock" "$0" supervise
fi
run() {
    name=$1
    shift
    while :; do
        # Keep the previous run's diagnostics without growing a boot log forever.
        [ ! -e "$state/$name.log" ] || mv -f "$state/$name.log" "$state/$name.previous.log"
        "$@" >"$state/$name.log" 2>&1 || :
        sleep 5
    done
}
ai() {
    ip=$(hostname -I | tr ' ' '\n' | awk '/^[0-9]+\./ { print; exit }')
    [ -n "$ip" ] && nice -n 10 makepad-app-ai-hub --host "$ip" --port 8765
}
wm() {
    [ -e "$state/offscreen.enabled" ] || { sleep 10; return; }
    /opt/makepad/bin/run-offscreen
}
devhub() {
    revision=/opt/makepad/bin/devhub.revision
    if [ -r "$revision" ]; then
        DEVHUB_BUILT_AT=$(cat "$revision")
        export DEVHUB_BUILT_AT
    fi
    nice -n 5 makepad-devhub serve --node "$state/node.conf"
}
run devhub devhub &
run aihub ai &
run offscreen wm &
wait
