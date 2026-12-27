# TODO

## Glass: cheaper frames, at the monitor's full rate

`mako-shell` averages about 1% of the processor on an 8-core PC (16% of one thread), most of it the
live glass of the menu bar and the Dock being captured and drawn again as something moves behind.

- It has to keep following the monitor's refresh rate. With fewer frames what is behind the glass
  looks wrong, and glass put to rest glitches when the screen suddenly moves.
- So each frame has to cost less: capture and draw only what changed, take less area, share what two
  surfaces on one display do twice, skip passes whose result is not seen.
- Measure first, by thread and by cause: a video behind, a window dragged, only the pointer, nothing.

## Sonari's weight: what is left

- What of a page is seen through the toolbar is sent to the graphics card for every frame it scrolls,
  about 0.15 ms each, whatever the size of the screen (`Wash::put`). One tall picture that only moves
  would do, but its fade and the limits for what is written over it are now of each frame.
- In a 4K window Sonari itself keeps some pictures as large as the window (33 MB each): the window's
  own, the Start Page's two, ready for it to open at once, and Windows' copy of the shadow. For some
  ten seconds after the Start Page is made ready there are more.
- The shadow is sent to Windows whole at each size (`UpdateLayeredWindow`). A nine-grid brush of the
  compositor would need its corners alone, and nothing sent as the window is dragged: it is shared by
  all of Mako's windows (`settings_shadow.rs`).
- Windows gives the window a region of its own at each size (`uxtheme`, for the title bar it thinks
  there is), about 4% of a step. `SetWindowTheme` with empty names stops it; to be seen with a
  maximized window beside a second monitor.
- A window made again without its glass stays so until it is closed.
- The Finder's window may blur what is behind all of it too: see `set_glass_width`.
- Not measured on a card built into the processor, nor on a real screen larger than 1920 × 1080.

## Sonari: the engine's own pages that are left

- Its warnings of a dangerous site and of a computer with the wrong date are still the engine's pages
  (`sonari/errors.rs`, `Stands::Its`).
- A tab that another of the same site opened (`window.open`, with its opener) hands no message to the
  window. The lists fall back to the engine's there (`select.js`); see whether AutoFill and the blur
  under the toolbar are missing too.

## Fields and titles: what is left

- The searches of Mako's Settings and of its activity window take a press of the mouse and no drag:
  `TextField::press_at`, `choose_at` and `pull` do it for all of Sonari's (`sonari/choosing.rs`).
- An emoji in the title of a tab of Sonari's is an empty box: `TextEngine` draws in one colour.

## Sonari's microphone and camera: what is left

- The one chosen is found by its name, which is all that Windows and the engine both say: of two alike,
  the first is had.
- It is given where a page asks with `mediaDevices.getUserMedia`. The old `webkitGetUserMedia` and the
  engine's own speech recognition go on with Windows' own.
- A frame of another site in a page that is open gets it once the page loads again.
- The list does not change while its menu is open: one plugged in meanwhile is there the next time.
- The search of the settings minds the accents: `camera` does not find *Câmera*.

## Writings set by the system: what is left

- A field that reads from the right keeps its words at its left end, and a list its lines: nothing of
  the interface is turned around.
- Between words that run one way and the other, the caret is by the letter it was typed after, as on
  Windows; a Mac shows both places.
- Mako's Spotlight and the Notes app draw them, but place the caret and what is chosen as if they ran
  from the left. `TextEngine::letter_edges` says where the letters are.
- The letters are Windows' own (Segoe UI, Nirmala UI, Leelawadee UI): Mako iPanema has none of these.

## Sonari that installs itself: what is left

- Windows cannot delete a program that runs: the one that uninstalled itself is left in the temporary
  folder (`sonari-gone-<n>.exe`), for Windows to clear away. It stays in its own folder where the
  temporary one is on another disk.
- *Uninstall and Delete Everything* leaves Mako's own files in `MakoShell` (`capture.log`, `dock.json`
  and the like), which a Sonari alone writes too.
- A taskbar pin of the file that was downloaded goes on starting that file.

## Sonari: downloads as good as a download manager's

Bring what [AB Download Manager](https://github.com/amir1376/ab-download-manager) does together with
Sonari's own downloads, in Sonari's look. It is written in Kotlin and licensed Apache-2.0; its ideas
are written anew in Rust, and none of its code is in Sonari.

Done: a file in several parts at once, and one that goes on after Sonari was closed
(`sonari/in_parts.rs`, `shell-core/src/sonari/parts.rs`), with the engine's own download as the way
back (`sonari/web_files.rs`).

- A speed limit, for all of them and for one.
- Queues, and hours in which they run.
- Files that were stopped going on by themselves when Sonari opens, if wanted.
