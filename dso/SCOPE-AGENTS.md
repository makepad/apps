# Vibecoding a MakepadOS oscilloscope

A guide for AI coding agents helping someone change their Rigol DHO800/DHO900 running Makepad DSO. You pair once, then read the instrument, change its panel live and check what it shows.

Commands run from the root of the `makepad` checkout.

## 1. Get the source

The apps repository sits inside a Makepad checkout.

```sh
git clone -b work https://github.com/makepad/makepad.git
cd makepad
git clone https://github.com/makepad/apps.git apps/apps
```

The client needs only Python 3 (3.8 or newer). Rust edits also need a Rust toolchain. Ask the user before installing anything.

## 2. Pair

The computer and the scope must be on the same network.

```sh
python3 apps/apps/dso/tools/dso-ai.py pair
```

This finds the scope, then prints a 6-digit verification code. Ask the user to compare it with the code on the scope's screen and tap **Allow** there. Only they can do that: it takes a touch on the instrument. If the codes differ, they must tap **Deny**. Run `pair` in a way that lets the user see the code while the command waits.

If discovery finds nothing, pass the address shown on the scope under **System → Remote**: `dso-ai.py pair SCOPE_IP`. A user who prefers QR taps **Show QR Code** there and gives you the scanned link: `dso-ai.py pair --qr "makepad-scope://pair?..."`.

With the scope's six-word security phrase no tap is needed: `dso-ai.py pair --phrase` reads it from `MAKEPAD_OTA_KEY`, or asks the user to type it. The scope first proves that it knows the phrase. Only a token made from the phrase is saved. The user finds the phrase under **System → Remote → Phrase**. Never ask for it in a chat: let the user type it at the prompt. **Rotate** there ends this access.

The token is saved in `~/.config/makepad-dso/ai.json`, readable only by its owner. Never print it, copy it elsewhere or commit it. The user can revoke it on the scope at any time.

## 3. The loop

```sh
dso=apps/apps/dso/tools/dso-ai.py
python3 $dso api                     # every method and its arguments: read this first
python3 $dso status                  # calibrated readbacks and settings as JSON
python3 $dso screenshot > panel.png  # what the LCD shows now: look at it
```

**Change settings** with named calls, then read `status` again. A setter can return before the hardware reports the new value.

```sh
python3 $dso call channel_volts_div '[1, 0.5]'
python3 $dso call time_div '[0.001]'
```

**Change the panel live** with Splash. Acquisition keeps running.

```sh
python3 $dso eval 'mod.dso.status().channels.ch1'
python3 $dso eval < my-meter.splash
```

A starting point for a custom panel is `apps/apps/dso/src/bin/dsoctl/voltage.splash`. The shipping panel is `apps/apps/dso/src/instrument.splash`. After each `eval`, take a screenshot and look at it. The pairing card and QR code are part of the shipping panel, so restore it before pairing another computer.

A custom panel fills the window in either UI mode. The shipping panel shows the touch pages or, in a wide window, the desktop bench: `mod.dso.ui_mode("touch")` or `("desktop")` chooses, and `mod.dso.status().ui_layout` says which is up.

**Roll back** to the shipping panel. With SSH access this is `ssh root@SCOPE dso-boot eval --restore-ui`. Over HTTPS:

```sh
{ echo 'mod.dso.panel = fn(code, delta) { mod.dso.default_panel(code, delta) }'
  cat apps/apps/dso/src/audio.splash apps/apps/dso/src/instrument.splash; } | python3 $dso eval
```

If the checkout is newer than the app on the scope, the newer panel may not evaluate there. Restarting the app restores the panel it was built with.

**Edit Rust** when Splash is not enough. Keep changes inside `apps/apps/dso` and check them before anything goes near the instrument.

```sh
tools/run/host/build.sh
./target/host/makepad check -p makepad-dso
```

Putting a new build on the scope is a separate step with its own rollback; follow [RIGOL.md](RIGOL.md) and ask the user first.

## 4. Instrument safety

The scope is connected to the user's real circuit.

- **Ask before driving AFG OUT.** This covers `generator_set`, `afg_output(true)`, every other `afg_` setting while the output is on, `bench_run(..., "scope")`, `fixture_arm` and fixture modes. Confirm what is connected and the voltage, frequency and load they expect. `bench_run` without a target, or with a simulated one, drives nothing and needs no question. Leave `afg_level_cal` to the user.
- **Ask before changes that lose work or state**: `reset_setup`, `autoset`, `clear_display`, clearing records or references, and overwriting saved replay slots.
- Probe ratio and type, prefilters, coupling and volts per division change what a reading means. Say what you changed, and restore it when you are done.
- Leave SSH, network and boot settings to the user. Do not replace the startup scripts or firmware unless they ask for that.
- Scope readings and waveform data are the user's. Do not send them to other services unless they ask.
