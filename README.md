<p align="center"><img src="assets/icon-256.png" alt="nvright icon" width="96"></p>

<h1 align="center">nvright</h1>

A Neovim GUI for Windows and Linux. I wanted two things from it: low input
latency and text as sharp as in Zed.

It's a native app in Rust (winit, wgpu). On Windows the text goes through
DirectWrite and Neovim runs in your WSL distro, or a native `nvim.exe` if
there's no WSL. On Linux it starts the `nvim` on your `PATH`. Your usual config
and plugins either way.

![Demo: cursor trail, smooth scrolling, typing, multicursors, the explorer with file icons, a dimmed split, the file picker, the markdown preview and an image in a buffer](assets/screenshots/demo.gif)

![Code view](assets/screenshots/code.png)

![The markdown preview, next to this README](assets/screenshots/preview.png)

## Install

With [Scoop](https://scoop.sh):

```
scoop bucket add nvright https://github.com/johnright/nvright
scoop install nvright
```

That puts `nvright` on the `PATH` and in the Start menu. Or take the zip from
[Releases](https://github.com/johnright/nvright/releases) and put
`nvright.exe` anywhere. Neovim itself goes in your WSL distro, see
[Requirements](#requirements).

On Linux: the tarball from Releases, `makepkg -si` in `pkg/arch` on Arch, or
`cargo build --release` anywhere else.

## Why

I run Neovim in WSL on a Windows laptop. Typing in a GUI never felt quite as
immediate as I wanted, and after Zed I missed its text: real ClearType,
rasterized by DirectWrite with the system gamma and contrast, not an
approximation.

So I started this to see how far I could get caring mostly about those two
things. It started for one setup, Windows with Neovim in WSL. Then it turned
out to run on Linux too.

On my machine, with a full config (treesitter, LSP, completion), key press to
presented frame is about **3 ms median, 5 ms p90**, and nearly all of that is
Neovim itself: drawing a frame takes about half a millisecond. Use `--latency`
to measure it on yours. It sits at around 70 MB in Task Manager, almost all of
it graphics driver; the app's own heap is a couple of MB.

The longer story is [on my blog](https://johnright.github.io/posts/nvright-latency/).

## Features

- Text: DirectWrite + ClearType subpixel AA, gamma/contrast correction in
  the shader via dual-source blending. Ligatures are shaped per segment but
  stay anchored to the grid. Font weight and size come from `guifont` (Neovide
  syntax). OpenType features with `font-features`: stylistic sets, character
  variants, ligatures off. Color emoji.
- Redraws only on Neovim `flush`, or during animations, paced to
  the monitor refresh with `DwmFlush`. Mailbox presentation, per-row instance
  caching, nothing done on idle frames.
- Animations, all optional: Neovide-style cursor trail, smooth scrolling
  per window, fade-in of typed characters, the text right of the cursor
  sliding over when you type mid-line, and floats fading in as they open.
- **Markdown preview** in a panel next to Neovim, drawn by the GUI
  (`Ctrl+Shift+M` or `:NvrightPreview`). Proportional text, headings in
  the colorscheme's colors, lists, task lists, quotes, GitHub alerts,
  footnotes, tables, code blocks highlighted with Neovim's treesitter parsers,
  the HTML you find in READMEs (centered logos, `<kbd>`, ...), and local or
  remote images in PNG/JPEG/GIF/WebP/SVG, badges side by side. It updates as
  you type and scrolls with the Neovim window. Clicking a link opens it (web,
  `#heading`, or another file in Neovim); clicking anywhere else moves the
  cursor to that line. Parsing and layout run on a separate thread and don't
  affect typing latency. `Ctrl+Shift+V` with an image in the clipboard (a
  screenshot, say) saves it as a PNG next to the file and inserts the link;
  dropping an image file on a markdown buffer inserts a relative link.
- Images in Neovim: [snacks.image](https://github.com/folke/snacks.nvim/blob/main/docs/image.md)
  works. nvright speaks the part of the kitty graphics protocol it uses
  (unicode placeholders), so images scroll, split and sit under floats like
  any other text. PNG, JPEG, GIF, WebP and SVG are decoded by the GUI, no
  ImageMagick needed. On Neovim 0.13, images from `vim.ui.img` show up too.
- Neovim 0.13 multicursors are drawn as real cursors: bars in insert mode,
  hollow blocks in normal mode, in the cursor's color.
  `cursor-effect` draws a ring or a few sparks where it lands after a
  jump, off by default.
- A scrollbar over the right edge of each window, shown while scrolling or
  under the mouse, with marks for search matches, diagnostics and gitsigns
  hunks. Drag it or click the track to jump.
- `:NvrightShot` copies lines as an image, in your font and colors and
  without the cursor: select some code, `:'<,'>NvrightShot`, paste it in a
  chat or a slide. `:NvrightShot code.png` saves a file instead. Only the
  lines on screen end up in it.
- **Box drawing** characters and block elements are drawn by the GUI to fill
  the cell, so borders, tree guides and the Neovim logo stay joined with any
  `linespace`.
- ext_multigrid, one grid per Neovim window. Floating windows get soft
  shadows, `winblend`/`pumblend` transparency and a dimmed backdrop when
  focused. The splits without the cursor can be dimmed a little too
  (`dim-inactive`, off by default).
- On the Windows side: native title bar and icon, `background` following the Windows light/dark
  mode if you want (`system-theme`), Start menu shortcut, remembered
  window geometry (maximized too), no white flash on startup, full mouse
  support, AltGr and IME-composed text, Ctrl +/-/0 zoom, Alt+Enter to
  maximize, files dropped on the window open in Neovim (Windows paths are
  turned into WSL ones). Optional translucent background with acrylic blur.
  Recent files and folders in the taskbar jump list (right click the icon),
  kept in `recent` next to the config.
- File icons as real images instead of Nerd Font glyphs (`icons`), in the
  explorer, pickers, oil, the statusline, anywhere the icon comes from
  mini.icons or nvim-web-devicons. `icons = "symbols"` uses the built-in
  [Symbols](https://github.com/miguelsolorio/vscode-symbols) set, a folder
  path loads any VS Code icon theme made of SVG files (an unpacked `.vsix`
  or a clone of its repo), VS Code itself isn't needed. The path can be a
  Windows one (in `config.toml` with single quotes,
  `icons = 'C:\Users\me\icons\material'`) or one inside the distro,
  `~/icons/material`. Off by default.
- Starts `nvim` through `wsl.exe` in the distro and folder taken from
  the current directory, and kills it when the window goes away. `:restart`
  works too: the window stays open and reattaches to the new server through a
  small bridge run by `nvim -l` in WSL.

## Requirements

- Windows 10/11 with a Vulkan or DX12 GPU.
- WSL with Neovim 0.12.5 or newer installed in the distro (tested with 0.12.6
  and 0.13.0). Without WSL it runs the `nvim.exe` on the `PATH`
  instead, see [Without WSL](#without-wsl).
- Linux: Wayland or X11, Vulkan or OpenGL, Neovim 0.12.5 or newer.
- A Nerd Font if your config uses icons.

## Building

nvright is developed in WSL and cross-compiled for Windows with
[cargo-xwin](https://github.com/rust-cross/cargo-xwin).

One-time toolchain setup (in WSL):

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --component llvm-tools,clippy,rustfmt
rustup target add x86_64-pc-windows-msvc
cargo install cargo-xwin --locked
```

The first build downloads the MSVC CRT and SDK into `~/.cache/cargo-xwin`; the
linker is `rust-lld`.

```sh
scripts/build-win.sh --release   # build, install and create the Start menu shortcut
scripts/run-win.sh --release     # same, then launch it with logs in the terminal
scripts/build-win.sh             # debug build with a console window
cargo check && cargo test && cargo clippy --all-targets   # quick checks on Linux
```

On Linux itself `cargo build --release` is all it takes.

The release build is installed to `%LOCALAPPDATA%\nvright\bin\`, plus a
`nvright` entry in the Start menu that starts Neovim in your WSL home.
Launch that copy. An `.exe` run from the WSL filesystem is sometimes a stale
cached version. Installing fails while an instance is running, since Windows
locks the file.

## Usage

```
nvright [options] [file...] [-- arguments for nvim]
```

Started from a WSL terminal, Neovim opens in the current folder of that distro.

### Options

| Option | Default | |
|---|---|---|
| `--font <family>` | from `guifont`, then Cascadia Mono | font family |
| `--font-size <pt>` | from `guifont`, then 12 | font size |
| `--font-weight <100-900>` | from `guifont` (`:w500`), then 400 | text weight |
| `--antialias <subpixel\|grayscale>` | subpixel if ClearType is on | text antialiasing |
| `--hinting <none\|full>` | none | glyph hinting |
| `--font-features <list>` | | OpenType features: `ss01 cv05 zero` turns them on, `-calt` off, `cv01=2` picks a variant |
| `--cursor-animation <ms>` | 60 | cursor animation, 0 = off |
| `--cursor-trail <0-1>` | 0.4 | how far the leading corners run ahead |
| `--cursor-effect <none\|ripple\|sparks>` | none | a ring or a few sparks where the cursor lands after a jump |
| `--scroll-animation <ms>` | 120 | smooth scrolling, 0 = off |
| `--text-fade <ms>` | 70 | fade-in of typed characters, 0 = off |
| `--text-slide <ms>` | 0 | slide of the text after the cursor when typing mid-line |
| `--float-animation <ms>` | 100 | floats fade in and rise a few pixels, 0 = off |
| `--backdrop <0-1>` | 0.3 | dimming behind a focused floating window |
| `--dim-inactive <0-1>` | 0 | dimming of the splits without the cursor |
| `--touchpad-speed <n>` | 3.5 | lines scrolled per cell height of finger travel, where the touchpad scrolls in pixels (Linux) |
| `--opacity <0.1-1>` | 1 | opacity of the default background, text stays opaque |
| `--blur` | | acrylic blur behind a translucent window (Windows 11) |
| `--system-theme` | | set `background` from the Windows light/dark mode, and change it when Windows does |
| `--preview-width <0.2-0.8>` | 0.45 | share of the window taken by the markdown preview |
| `--preview-font <family>` | Segoe UI | font of the markdown preview |
| `--preview-font-size <pt>` | the editor font size | text size of the markdown preview |
| `--no-floating-shadow` | | no shadows under floating windows |
| `--key-<action> <keys>` | see below | GUI shortcuts, in Neovim notation; `none` leaves the key to Neovim |
| `--icons <theme>` | off | file icons drawn as images: `symbols`, or the folder of a VS Code icon theme (mini.icons or nvim-web-devicons) |
| `--no-ui-img` | | leave `vim.ui.img` to Neovim (0.13+) |
| `--no-multicursor` | | draw Neovim 0.13 multicursors as plain highlights, not as cursors |
| `--no-multigrid` | | single grid, Neovim composes the windows |
| `--present-mode <mode>` | mailbox, else fifo | `fifo`, `fifo-relaxed`, `mailbox`, `immediate` |
| `--bg <#rrggbb>` | | background color before Neovim sends its own |
| `--latency` | | log the latency of every input |
| `--log <filter>` | `warn,nvright=info` | `env_logger` filter |
| `--distro <name>`, `--cwd <path>` | from the current directory | where to start Neovim |
| `--nvim <path>`, `--wsl <path>` | `nvim`, `wsl.exe` | executables |
| `--shell <path>` | | start Neovim through a login shell (for its `PATH`) |
| `--no-wsl` | when there is no WSL distro | run `nvim` directly, without WSL |
| `--ssh <host>` | | run `nvim` on another machine, see [Over SSH](#over-ssh) |
| `--ssh-nvim <path>` | `nvim` | the executable on that machine |
| `--config <path>` | see below | configuration file |

### Configuration file

Every option can also go in `%APPDATA%\nvright\config.toml`
(`~/.config/nvright/config.toml` on Linux), with the same name and no
`--`. The command line wins over the file.

```toml
font = "FiraCode Nerd Font"
font-size = 13.5
font-weight = 500
font-features = "ss02 zero"
text-fade = 120
text-slide = 120
# args = ["-u", "~/.config/nvim/minimal.lua"]
```

The window position, size and maximized state are saved in `window.toml` in the
same folder.

### Neovim side

`g:nvright = 1` is set before your config loads, for GUI-only settings:

```lua
if vim.g.nvright then
  vim.o.guifont = 'CaskaydiaCove\\ Nerd\\ Font:h13.5:w500'
end
```

It's worth turning off plugins that animate inside the grid (`snacks.scroll`,
`smear-cursor`, ...) when `vim.g.nvright` is set. nvright animates the
cursor and scrolling itself, without holding back the real update.

For images, enable snacks.image only here. With `doc` off markdown stays plain
text and its images show up in the preview instead:

```lua
require('snacks').setup {
  image = { enabled = vim.g.nvright ~= nil, doc = { enabled = false } },
}
```

### Without WSL

If WSL has no distro installed, or `nvim` is set to a Windows path
(`nvim = 'C:\Program Files\Neovim\bin\nvim.exe'`), nvright starts that
Neovim directly. `--no-wsl` forces it, `--distro <name>` goes back to WSL.
The preview, images, drag and drop and the jump list work the same, with
Windows paths.

### Over SSH

`:NvrightSsh me@devbox` opens a new window with Neovim running on that
machine, through the `ssh` that ships with Windows; Tab completes the hosts
of `~/.ssh/config`, and `Ctrl+Shift+N` lists them too. From outside it is
`nvright --ssh me@devbox`, and `ssh = 'devbox'` in `config.toml` makes every
window start there. The title bar starts with the host, so you can tell the
windows apart. The value is what
you would type after `ssh`: a `Host` from `~/.ssh/config`, `user@host`, with
options before it if you need them (`--ssh "-p 2222 me@devbox"`). A password,
a key passphrase or the question about a new host key come up in a small
window; with a key in the agent there is nothing to answer.
`--cwd` and file arguments are paths on the host. The host runs plain `nvim`
whatever `--nvim` says for this machine, `--ssh-nvim <path>` picks another one. `:restart`
works.

Files stay on the host: the preview shows text but not local images, and
dropped files and the jump list are off.

### Shortcuts

These are handled by the GUI and never reach Neovim:

- `Ctrl` + `+` / `-` / `0`, `Ctrl` + mouse wheel: zoom;
- `Alt` + `Enter`: maximize / restore;
- fullscreen, without the title bar and over the taskbar, has no key until you
  give it one (`key-fullscreen = "<F11>"`): F11 is a common debugger mapping;
- `Ctrl` + `Shift` + `V`: paste the Windows clipboard in any mode. In a
  `:terminal` it is a bracketed paste, so multi-line commands are not run.
  An image is saved next to the current file and linked;
- `Ctrl` + `Shift` + `N`: new window in a WSL distro or on a `Host` from
  `~/.ssh/config`, picked from a list (same as `:NvrightNew`,
  `:NvrightNew Ubuntu` skips the list). The taskbar
  jump list has one entry per distro too;
- `Ctrl` + `Shift` + `M`: show / hide the markdown preview (same as
  `:NvrightPreview`, `:NvrightPreview!` hides it). It follows the
  current markdown buffer and keeps the last one while you edit other files.
  The mouse wheel over the panel scrolls it on its own until Neovim scrolls.
  A click on a link follows it, anywhere else it moves the cursor to that line;
- `Ctrl` + click on a URL opens it in the browser, on a path opens the file,
  at the line if there is one (`src/main.rs:12:5`, `app.ts(40,7)`). Works on
  compiler output in a `:terminal` too: relative paths are looked up from the
  shell's current folder.

The keyboard ones can be moved or given back to Neovim, with one option
each: `key-paste`, `key-preview`, `key-new-window`, `key-zoom-in`,
`key-zoom-out`, `key-zoom-reset`, `key-maximize`, `key-fullscreen`. The value
is one or more keys in Neovim notation, `none` turns the shortcut off:

```toml
key-fullscreen = "<F11>"
key-zoom-in = "<C-+> <C-=>"
key-zoom-reset = "none"
```

## Measuring latency

With `--latency` every input logs its timeline: `nvim` (round trip to WSL plus
Neovim's work up to `flush`), `queue`, `wait`, `vsync` and `render`. A
p50/p90/p99 summary is printed every 20 samples and on exit. Run it from a WSL
terminal to see the log:

```sh
scripts/run-win.sh --release -- --latency some_file.ts
```

## How it works

- `src/nvim/`: launches `nvim --embed` via `wsl.exe` (inside a Job object, so it
  dies with the window) and parses the `ext_linegrid` redraw events.
- `src/editor/`: grid state with stable row ids, highlights, multigrid layout,
  and the change log that drives the animations.
- `src/renderer/`: one instanced pipeline for backgrounds, glyphs and
  decorations, a glyph atlas, per-row instance caching, DirectWrite (Windows)
  or swash (elsewhere) rasterization, box drawing done by hand, and the
  cursor/scroll/text animations.
- `src/kitty.rs`: kitty graphics for snacks.image. A Lua shim reroutes what
  snacks writes to the terminal, images are decoded and fitted on a thread and
  end up in the glyph atlas, one slice per placeholder cell.
- `src/preview/`: the markdown preview. A small Lua module installed at attach
  time sends the buffer text (debounced), the treesitter highlights of its code
  blocks (cached per block), the visible lines and the theme colors;
  `pulldown-cmark` parses it and `cosmic-text` lays it out into glyphs,
  rectangles and images on a background thread, drawn by the same pipeline as
  the grid (plus a textured quad per image). Images are decoded with `image`
  and `resvg` (SVG); remote ones are downloaded with the system `curl`.
- `src/app.rs`: the winit event loop, input translation and window management.

To regenerate the icon after editing `assets/icon.svg`:

```sh
cargo run --release --manifest-path tools/icon/Cargo.toml
```

## Support

nvright is free and stays that way. If it saves you time you can
[sponsor it on GitHub](https://github.com/sponsors/johnright).

## Roadmap

What's planned is in [ROADMAP.md](ROADMAP.md). If something breaks on your
setup, open an issue.

## License

MIT, see [LICENSE](LICENSE). The built-in icons are
[Symbols](https://github.com/miguelsolorio/vscode-symbols) by Miguel Solorio,
MIT ([assets/symbols.LICENSE](assets/symbols.LICENSE)).
