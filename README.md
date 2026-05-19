# Loupedeck OpenDeck Plugin

A plugin for OpenDeck for Loupedeck devices (with a proud support of exactly 1 device).

Currently the only supported device is `Loupedeck Live` V 2.00, since it's the only one I personally own. Adding support for Live V 1.00 and Live S should be trivial. Contact me via issues if you're a happy owner of such device and want to see it supported.

## Build

```bash
./build.sh
```

The release package is written to `build/opendeck-loupedeck.plugin.zip` and
contains Linux, macOS, and Windows binaries.
`./build-release.sh` is an alias for the same release build.

For a Linux-only debug package:

```bash
./build-debug-linux.sh
```

The debug package is written to `build/opendeck-loupedeck-debug-linux.sdPlugin.zip`.

## Device Access

The plugin opens the Loupedeck serial port directly. On many Linux desktops this
works through an active user session with `uaccess`, or by adding the user to the
`dialout` group.

If OpenDeck cannot open `/dev/ttyACM*`, install the optional udev rule:

```bash
sudo cp 40-opendeck-loupedeck.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules
sudo udevadm trigger
```

## Development

Set `LOUPEDECK_PORT=/dev/ttyACM0` to force a specific serial port.

Set `LOUPEDECK_DUMP_EVENTS=1` to log raw device events.
