# Motion review

This pass is intentionally limited to visible discontinuities. It is not a
blanket page-animation layer or a second render loop. The frame ceiling and
operating-system Reduce Motion setting are shared with the existing UI.

| Surface | What was audited and changed |
| --- | --- |
| Enlarged album or playlist cover | Reused the app's existing native-style dialog enter and inert exit snapshot. The cover stays centered, the scrim fades with it, and the same cover click, outside click, and Escape close it. Focus returns to its opener. |
| Confirmation, editor, shortcuts and update dialogs | Already use Fastframe's time-based modal fades. Left their focus rules, hitboxes and action timing in place. |
| Cover cards on Home, browse and search | Short hover fill and Play reveal. The hover-only button uses a stable explicit ID, so opening it does not reassign later card widgets. An exiting button is paint-only, not a hidden click/focus target. |
| Play discs | Fill and lift follow the same eased time. An exiting card's Play disc completes its size change even though it no longer takes input. The icon size and the hitbox do not animate. |
| Seek and volume sliders | Hover blends the bar and reveals the thumb, with no transition delay for drag, press or keyboard focus. Wheel, click and seek semantics are unchanged. |
| Now Playing artwork expansion control | A short reveal replaces the instant visual jump. A hidden or already-expanded sidebar still has no expansion target. |
| Notifications | Keep the existing short entry and expiry fades. All notifications use the same timestamp for a frame and request their earliest deadline only. A covered window draws none. No polling during the steady part. |
| macOS notch | One 160 ms incoming metadata fade to full opacity, never an old fade applied to a new title. An interrupted collapse reverses without leaving an invisible oversized clickable window. The AppKit path respects Reduce Motion. |
| Themes, lyrics, drag and card metrics | Theme transitions, karaoke line color, scroll-to and drag-room shifts already have time-based motion. Kept their clocks and accessibility behavior. |
| Right/left panels and toolbar | Covered by the separate drawer/sidebar/top-bar review. No new animations from this pass touch their layout. |
| Menus and device chooser | Existing egui/Fastframe popovers use theme/OS-controlled entry motion. Dismissal stays immediate so the next click can reach its intended target. |
| Album art loading, track/page switches and mini-player skins | No whole-grid image crossfades, no frozen whole-page snapshots, and no rewritten Winamp/WMP skin clocks. Art already keeps its loaded stand-in where appropriate. Immediate state changes avoid extra textures, delay or unintended skin behavior. |

Hover state is bounded to four entries per viewport and control family; it
does not retain the full browse list. Hidden views and reduced motion snap
to endpoints. The hover and notification helpers ask for native frames
only while a visible animation is in progress, and no timer thread runs.
Real Metal presentation and macOS notch appearance must be verified on
the relevant native system; egui state tests do not establish display FPS.
