# Bud Office · 牛马办公室

A pixel office for [Gizlet OS](https://github.com/gizlet/os) handhelds such as the R36S. Every Codex or Claude Code session on your paired Mac or Windows PC is a character at a desk. It types while the agent works, shows what it is doing in a speech bubble, knocks when it needs your approval, and plays a chime and an optional voice cue when the turn ends.

![The office](store/screenshots/office.png)

| Details | Needs you | Pairing |
| --- | --- | --- |
| ![Details](store/screenshots/detail.png) | ![Needs you](store/screenshots/pending.png) | ![Pairing](store/screenshots/pairing.png) |

## How it works

The handheld runs a small web server on port 8787. Start → **Connect computers** shows its address and a six-digit pairing code. On the computer, open the address, enter the code, choose macOS or Windows and the agents, and run the one command the page gives you. That command installs a forwarding hook in `~/.bud-office` and adds it to `~/.codex/hooks.json` and `~/.claude/settings.json`, keeping every other setting; running it again repairs the setup, and the page also gives the command that removes it. In Codex, trust the new hooks once (`/hooks` in the CLI, or Settings → Hooks in the app).

Hooks run in the background and post each event to `http://HANDHELD:8787/v1/hook/AGENT/TOKEN` with a per-computer token, sending at most 48 KiB. The handheld turns them into working, needs you, done, failed, and status unknown after a quiet spell. Approvals stay on the computer.

If the setup command or existing hooks stop reaching the handheld, open the pairing page at the address currently shown on the handheld and rerun that computer's setup command. The command and the forwarder use the hostname or IP address from the browser first.

Paired computers and settings are kept in `config.json` in the app's save folder (`GIZLET_SAVE_DIR`) on the data partition.

### Task board

After pairing, the same page opens on a task board for every session in the office. Sessions are grouped into **Needs you** (approvals and failures), **Working**, **Done** and **Idle**. Each card shows the session's character and desk, its task, current tool, any approval request, reply or error, and how long it has been in that state. Click a card to show its full text. Filter the board by computer or by text in a project or task. The **Computers** and **Settings** tabs pair computers and change the office's scene, music and sounds.

### Pair a Mac that runs Magpie

Select **Use Magpie on this Mac** on the pairing page and run its setup command on that Mac. The installer replaces this Mac's Bud Office hooks with a background relay that reads `http://127.0.0.1:3425/v1/magpie/concurrency`. Each active session gets one character, which follows later turns in the same session. When a Codex session has a matching local rollout, the relay sends the project name and a short preview of the current user message. Otherwise the details show the Magpie model when available. Select the hook setup for replies and approval alerts.

## Controls

| Button | Default keys | Action |
| --- | --- | --- |
| D-pad / Left stick | Arrows, W A S D | Choose a desk |
| A | Space, Enter, K | The agent's task, latest action and reply |
| X | I | Everything that needs you |
| Y | U | Next room: office, rainy café, space station |
| L1 / R1 | Q / E | Previous / next music |
| Start | P | Settings, Connect computers, About |
| B | Backspace, J | Back |

Controls come from [gizlet-device-input](https://github.com/gizlet/device-input) (`GIZLET_INPUT_CONFIG`, the defaults above, and `GIZLET_SWAP_AB=1`). Escape, Tab and modifier keys stay with the system. The office grows a row of four desks at a time, up to 24, and scrolls to the selected desk; arrows show when someone off screen needs you.

## Run on a computer

Requirements: [rustup](https://rustup.rs) and CMake (raylib-sys builds a desktop raylib).

```sh
cargo run --release                       # pairs with real computers on port 8787
BUD_OFFICE_DEMO=1 cargo run --release     # an office full of made-up agents
cargo test
```

`BUD_OFFICE_CAPTURE=shot.png` renders one 640×480 frame of the demo and exits; `BUD_OFFICE_VIEW` (`office`, `detail`, `pending`, `menu`, `pairing`, `about`), `BUD_OFFICE_SCENE`, `BUD_OFFICE_HOUR` and `BUD_OFFICE_AT` choose what it shows. On a Linux machine without a display, wrap it in `xvfb-run`. Other variables are listed at the top of [src/main.rs](src/main.rs).

Bud Office uses [rayui](https://github.com/gizlet/rayui) to measure and draw text on its pixel-art canvas. On newer Gizlet OS releases the launcher provides `GIZLET_FONT_DIR` with the Gizlet Sans regular and bold faces. Older Runtime 1 releases and desktop builds use rayui's bundled fonts when the font directory is absent or the pair is invalid. To compare the font paths on desktop, capture the `detail` view at `BUD_OFFICE_AT=13` with `GIZLET_FONT_DIR` set to a Runtime font directory, then capture again with it unset. The demo reply contains mixed Chinese and English text and introduces a new glyph after the first frame.

On a computer that runs a Magpie gateway, `BUD_OFFICE_MAGPIE=http://127.0.0.1:3425 cargo run --release` also shows the sessions working through it, without hooks: Magpie's `/v1/magpie/concurrency` tells which sessions have requests in flight, and for Codex sessions the rollout files in `~/.codex/sessions` add the project, prompt, tools and reply. Approvals ("needs you") still need the hooks.

## Build the package

`scripts/package.sh` builds the aarch64 binary against Gizlet runtime 1's raylib and writes `dist/io.gizlet.bud-office-VERSION-aarch64-unknown-linux-gnu-lite.gzl`. It needs Python 3.11+, zig, the Rust target `aarch64-unknown-linux-gnu`, and `GIZLET_RAYLIB_LIB` pointing at the folder with `libraylib.so` (`bazel build --config=r36s //runtime:raylib` in gizlet/os).

The package includes Ogg Vorbis sound effects and stereo music. Playback works offline. The default café jazz track plays as a 38.4-second loop.

Run `./scripts/dev.sh test` for the unit tests, `./scripts/dev.sh build` for a desktop build, and `./scripts/dev.sh package` for the handheld package. The Store distribution targets Gizlet OS on the handheld. Mac and Windows computers pair with it through the browser.

A `/ci` comment on a pull request runs the tests, renders five views, and builds the package. Every push to `main` publishes a GitHub pre-release and a Gizlet Store dev release at `v<version>-dev.<run number>`. To publish a stable release, tag a commit on `main` with `v<version>` matching [gizlet.toml](gizlet.toml), then raise the plain version for the next development cycle.

## Files

| Path | Holds |
| --- | --- |
| `src/server.rs`, `src/web/` | The web server, the task board and pairing page, and the setup and hook scripts it serves |
| `src/hooks.rs`, `src/office.rs` | Reading Codex and Claude Code events, and the state of every agent |
| `src/magpie.rs` | The optional Magpie source for the desktop build |
| `src/app.rs`, `src/scene.rs`, `src/sprites.rs`, `src/text.rs` | Drawing the office and the panels |
| `src/audio.rs`, `src/catalog.rs` | Audio playback and music selection |
| `assets/` | Characters, furniture, rooms, music and sound effects |
| `art/` | Scripts that turn the reference paintings in `art/reference` into the pixel art in `assets/` |

## Credits

- **Characters, furniture and rooms** were made for Bud Office from AI-generated reference art, reduced to pixel art by the scripts in `art/`, and are dedicated to the public domain (CC0).
- **Fonts:** Gizlet Sans from Gizlet OS, with Inter, Space Grotesk (SIL Open Font License) and Droid Sans Fallback (Apache 2.0) bundled through rayui.
- **Music** by OatCog, Yoiyami, Kimiko Ishizaka and contributors to the FreePD library (CC0). See [music credits](assets/music/CREDITS.md).
- **Sound effects and voices** by Kenney, Anonimski, alegemaate, OwlStorm and SkyRaeVoicing (CC0). See [sound credits](assets/sfx/CREDITS.md).

The code is MIT licensed.
