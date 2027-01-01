<p align="center">
  <img src="assets/banner.svg" alt="Mini Player for Stremio" width="100%">
</p>

<p align="center">
  <b>Picture-in-picture (PiP) for the Stremio desktop app on Windows: a floating, always-on-top mini player.</b><br>
  <sub>Unofficial project. Not affiliated with or endorsed by Stremio.</sub>
</p>

## Features

- **One shortcut:** press `Ctrl+Alt+P` to shrink Stremio, and again to put it back as it was
- **Controls when you need them:** they appear on hover and hide when you move away
- **Snaps to screen edges** and remembers its size and position
- **Three shapes:** 16:9, 2.39 and 4:3
- **Small:** one file, nothing to install, written in Rust
- **Leaves Stremio alone:** it only moves and resizes the window

## Install

1. Download the `.zip` from this repository's **Releases** page and extract it.
2. Run `stremio-mini.exe`. It appears in the system tray.
3. Open Stremio and press `Ctrl+Alt+P`.

The program isn't code-signed, so Windows may show a SmartScreen warning.
You can [build it yourself](#build-from-source) instead.

To start it with Windows, press `Win+R`, enter `shell:startup`, and put a shortcut to the `.exe` there.

## Controls

| Action | How |
| --- | --- |
| Mini player on or off | `Ctrl+Alt+P`, or click the tray icon |
| Move | Drag the top bar |
| Resize | Drag the bottom-right corner, scroll over the top bar, or use − and + |
| Change shape | Click the shape button (16:9) |
| Reset position, or exit | Right-click the tray icon |

## Compatibility

Developed and tested on Windows 11 with Stremio 5.0.31. Other versions may work but are untested.

## Troubleshooting

- **The shortcut does nothing:** another app may be using it. Click the tray icon instead.
- **Windows blocked the change:** if Stremio runs as administrator, run this as administrator too.
- **Stremio is stuck without a border:** start the mini player and press `Ctrl+Alt+P` twice, or restart Stremio.

## Privacy

It makes no network connections and collects nothing. The only file it writes is `stremio-mini.cfg`,
next to the `.exe`, containing the mini player's size, position and shape.

## Build from source

You need [Rust](https://rustup.rs) and the Visual Studio C++ Build Tools.

```
cargo build --release
```

The program is created at `target/release/stremio-mini.exe`. If the linker reports `LNK1104`, the folder
path is too long: move the project or set `CARGO_TARGET_DIR` to a shorter path.

## Contributing

Bug reports and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE). Stremio is a trademark of its respective owner and is named here only to describe compatibility.
