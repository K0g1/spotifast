<p align="center">
  <img src="docs/assets/images/logo.svg" alt="Spotifast logo" width="88" height="88">
</p>

<h1 align="center">Spotifast Motion</h1>

<p align="center">
  <strong>An independent Apple Silicon fork of <a href="https://github.com/crmne/spotifast">Spotifast</a>.</strong><br>
  <a href="https://github.com/K0g1/spotifast/releases/latest"><strong>Download for macOS</strong></a> ·
  <a href="#install">Install</a> · <a href="PACKAGING.md">Build from source</a> · <a href="LICENSE">MIT license</a>
</p>

## What's different

- **Settings → Appearance → Global frame rate** follows the current display by
  default. Select **120 fps** for that ceiling on a ProMotion Mac, or **60 fps**
  to use less power. The system can vary the actual presentation rate. Power
  saving and lower visualizer limits still apply. Static views don't need a
  permanent 120 Hz timer.
- The Mac renderer prefers Metal, with OpenGL available as a fallback.
  The Library slides from the left. Listening activity, Queue and Lyrics
  share a drawer on the right. Click again mid-slide to reverse it. The
  compact toolbar keeps Search accessible when both sides are open.
- Cover cards, Play buttons, seek and volume controls and the full-size
  cover viewer ease in and out without delaying clicks. macOS **Reduce
  motion** skips the transitions.
- Library rows prepare their artwork and text on demand. Search results,
  Home and podcast pages avoid copying entire collections every frame.
  Artwork cleanup copies only the keys of images it needs to discard.
- Automatic app update checks and installs start **off**. **Settings → About →
  Check for updates** checks [this fork](https://github.com/K0g1/spotifast/releases)
  only. In **Updates**, enable checks alone for notifications, or **Update
  automatically** to download signed updates and install them on the next start.
  Turning checks off also turns automatic installation off. The Spotify
  Soloist playback runtime has its own independent lifecycle.

## About Spotifast

Spotifast is a Spotify client written in Rust with
[egui](https://www.egui.rs) and [fastframe](https://fastframe.dev), the
framework behind a family of native desktop apps. It plays music through
[Spotify Soloist](https://spotifast.rocks/soloist/) or the built-in
[librespot](https://github.com/librespot-org/librespot) player, and has no browser engine.

The interface includes complete
[translations for all supported languages](docs/_reference/translating.md#languages-and-coverage).

**Playback needs Spotify Premium.** Free accounts can browse and search, but
cannot play music through Spotifast.

![Spotifast Home with the playlist library, recommendations, queue, and player visible](docs/screenshot.png)

<details>
<summary><strong>Watch Spotifast in action</strong></summary>

https://github.com/user-attachments/assets/a5f669ce-b3b7-4f8e-9933-976a78876c7e

</details>

[Features](#your-music-on-your-desktop) · [Install](#install) · [First playback](#start-listening) · [Mini player](#the-winamp-mini-player) · [MilkDrop](#music-in-motion) · [Help](#guides-and-help)

Since 0.15, setup leads with Spotify's
[Soloist player](https://spotifast.rocks/soloist/), with guided key setup,
one-time pairing and automatic renewal of expiring builds. New listeners and
people updating see this choice once after sign-in on supported platforms.
**Use the built-in player** keeps librespot, with Spotifast's EQ, visualizers,
local files and full queue editing. The choice is remembered.
On Linux with PipeWire, Soloist also supports Spotifast’s EQ and visualizers
through a private audio route. If your screen-sharing app lets you choose an
audio stream, select **Spotifast** to share playback at the level set in the app.
[Native audio support](https://spotifast.rocks/soloist/#native-audio)
adds EQ and visualizers on macOS 14.2 or newer, and visualizers on Windows 11,
including MilkDrop. Windows Soloist playback does not support audible EQ.
The Mac route keeps Soloist at full volume after redirecting its output,
then applies Spotifast’s volume after the visualizers, including mute. Phone
volume changes adjust that output level; Spotify’s indicator returns to 100%.
Windows visuals keep their level as Soloist’s volume falls and stop only when it is muted.
When enabled, Soloist appears as **This computer**; settings show the controls
that apply to it. Turning it off restores the built-in player's preferences.
While Soloist starts and its account is verified, the Spotify loading screen shows
**Verifying Soloist…** and waits to accept playback commands. Setup takes three
steps, and ends with choosing the named device in Spotify, with the built-in
player available as a quiet alternative below the card. If Soloist stops later,
a banner over the app says so while Spotifast restarts it, and offers **Try
again** if that does not work. **Settings → Spotify Soloist → Spotify access**
connects the separate Spotify session for Made for you, listening activity and
Spotify lyrics without changing players.

## Your music, on your desktop

| Feature | What you can do |
|---|---|
| **Library and search** | Browse playlists, Liked Songs, albums, artists, and podcasts. Open your liked songs by an artist from their page. Drag a row of cards sideways or use its arrows to see more. Discover upcoming albums on artist pages and open their countdown to pre-save. Search the catalogue and edit playlists you own. Skip songs already in a playlist when adding a selection. New playlists pick up Spotify's generated cover on the page and in the Library while you listen. A song radio counts the starting song in the mix. Copy a song's link, title, or artists from its menu. |
| **Local files** | Play the local files your playlists list from a folder you choose in Settings, at any sample rate. Names show spaces and accents correctly, including in cached playlists. |
| **Lyrics** | Spotify lyrics when the playback session is signed in, with LRCLIB as fallback. Temporary LRCLIB overloads retry and try search; older cached lyrics remain available during outages. |
| **Spotify Connect** | Play on this computer or control playback on your other devices, including Google Cast speakers and groups. Cast devices appear as they are discovered; frequently and recently chosen outputs rise to the top. Remote volume keeps your chosen level while Spotify updates. On Sonos, you can hear the volume change as you drag the slider, and the song you select stays highlighted while the speaker catches up. When playback moves from the selected device to another one, the controls follow it. If the selected device has left Spotify, Play can continue on this computer. The progress bar starts moving when the other device accepts a song. |
| **Queue** | Add songs to the queue, or choose **Play next** to put a song or selection first when playing on this computer. Previous highlights the song you are going back to as soon as you press it when the built-in player knows the history. |
| **Themes** | Choose light, dark, system appearance, or custom colours, with one theme for light mode and one for dark mode that switch with the system. On Omarchy, follow your desktop theme, in the panel, selection and muted shades each theme defines ([details](https://spotifast.rocks/settings-and-files/#follow-an-omarchy-theme)). |
| **Desktop controls** | Use keyboard shortcuts and media keys. In the built-in player, **Previous** restarts the first song when there is no earlier song. Keep music playing from the tray when supported by your desktop and settings, and start Spotifast with your computer, with its window or in the tray. |
| **Winamp mini player** | Use classic skins with an equalizer, playlist, and animated sound displays. |
| **MilkDrop** | Watch music-reactive visuals in a separate window or full screen. See platform availability below. |

## Install

1. Download the **macos-arm64.dmg** from [Motion releases](https://github.com/K0g1/spotifast/releases/latest).
   This is a build for Apple Silicon, not Intel. The package is ad-hoc signed,
   not Apple-notarized. macOS may ask for approval or block first launch.
   Verify the download against the signed checksums before running it.
2. Open the disk image and drag **Spotifast Motion.app** to **Applications**.
   Launch it from Applications, not from the disk image.
3. Quit any other copy of Spotifast before the first sign-in and playback
   setup. The apps use the same local sign-in ports. Motion keeps its own
   settings, cache and credentials. It won't reuse an upstream sign-in.
4. To go back, quit Motion and reopen your existing Spotifast app. If both
   apps are installed, macOS chooses which opens a `spotify:` link.

The project website, installer scripts and package managers referenced in
upstream documentation distribute **the original app**, not this build.

## Start listening

1. Register Spotifast with Spotify, as the sign-in screen shows: in the
   [Spotify developer dashboard](https://developer.spotify.com/dashboard),
   click **Create app**, Spotify's name for this registration, with the
   redirect URI `http://127.0.0.1:8989/login` and **Web API** ticked. It takes
   about two minutes and gives you a Client ID. Spotify requires Premium on the
   account that registers, so a Free account can't do this step itself and
   needs a Client ID from someone with Premium who adds the account to theirs.
   [Getting started](https://spotifast.rocks/getting-started/#make-a-spotify-app)
   has the steps.
2. Paste the Client ID into Spotifast and choose **Sign in with Spotify**.
   Approve access in your browser, then return to the app to see your library.
3. To listen on this computer, open the device menu in the bottom player bar
   and choose **Set up playback here**, also available in Settings.
4. Complete the separate playback approval in your browser. Your computer
   appears as a Spotify Connect device named **Spotifast**.

Library access and local playback have separate approvals. Spotifast remembers
both using your computer's protected storage. See
[Getting started](https://spotifast.rocks/getting-started/) for the full walkthrough
and [How it connects](https://spotifast.rocks/how-it-connects/) for the details.

## The Winamp mini player

A classic look for your music, with Winamp 2 `.wsz` and Windows Media Player `.wmz` skins, an equalizer,
a playlist, and animated sound displays. Switch with **Ctrl+M**
(**Cmd+Shift+M** on macOS), the shrink button, or Settings.
The spectrum analyser and oscilloscope also work in the collapsed title bar.

<p align="center">
  <img src="docs/assets/images/winamp.png" alt="Spotifast's Winamp mini player with the built-in skin, equalizer, and playlist" width="320">
</p>

[Explore the mini player](https://spotifast.rocks/winamp/), including skins,
window sizes, controls, and the return to the main player.

## Music in motion

MilkDrop reacts to music playing on this computer, with more than 10,000
presets downloaded on first use. Open it from the visualiser button,
Settings, or the mini player's **V** menu.

![MilkDrop visualiser displaying coloured concentric patterns in Spotifast](docs/assets/images/milkdrop-poster.jpg)

Included on **Linux**, **macOS**, and **Windows Intel/AMD** builds.
It is not included in the Windows on ARM download.
[Read the MilkDrop guide](https://spotifast.rocks/milkdrop/) for presets,
controls, and fullscreen mode.

## Guides and help

The upstream playback guide lives at **[spotifast.rocks](https://spotifast.rocks/)**.

| You want to… | Read |
|---|---|
| Sign in, set up playback, or configure themes, fonts, and proxies | [Getting started](https://spotifast.rocks/getting-started/) |
| Learn shortcuts and command-line controls | [Everyday use](https://spotifast.rocks/using-spotifast/) |
| Check storage sizes, clear cached audio and find stored files | [Settings and files](https://spotifast.rocks/settings-and-files/) |
| Understand scrolling performance and reduce loading delays | [Make it even faster](https://spotifast.rocks/make-it-even-faster/) |
| Fix "Spotify refused the audio key" or "Spotify is being slow" | [When something goes wrong](https://spotifast.rocks/troubleshooting/) |
| Understand what is stored and sent | [Privacy](https://spotifast.rocks/privacy/) · [How it connects](https://spotifast.rocks/how-it-connects/) |
| Check Spotify and librespot limitations | [What Spotify allows](https://spotifast.rocks/what-spotify-allows/) |
| Is it safe for my account? | [Account safety](https://spotifast.rocks/what-is-spotifast/#account-safety) |

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening an issue or pull
request. To look at the interface without a Spotify account, run:

```sh
cargo run --features demo -- --demo
```

Translations live in `assets/i18n/`; see
[Translating Spotifast](docs/_reference/translating.md). Release packaging
is described in [PACKAGING.md](PACKAGING.md).

## More native apps

**Want WhatsApp just as fast and native?** [ZapFast](https://zapfast.rocks)
is Spotifast's sibling. Both are built on
[fastframe](https://fastframe.dev).

## Spotify Connect updates

With local playback enabled, Spotify pushes changes from other devices over
Spotifast's existing Connect session. Playback changes trigger a refresh.
Volume-only changes appear directly for the active playback device without
an extra request; an unconfirmed volume change made in Spotifast takes
precedence. Push-triggered refreshes are at least a second apart and wait for
a pending playback read to finish. Changes received during that read are
folded into one follow-up.
Connect pushes are ignored when this computer is the active device both
before and after. A seek on another device triggers a refresh; the position
updates Spotify sends as a song plays on cause no requests. Regular polling
remains the fallback.

## Sonos playback

Sonos speakers use the Spotify Connect session for playback control. Enable
local playback first, then select the speaker in the device picker.

## Acknowledgements

Spotifast uses [librespot](https://github.com/librespot-org/librespot),
[egui](https://www.egui.rs), [fastframe](https://fastframe.dev), the [Inter](https://rsms.me/inter/)
typeface (OFL), and [Lucide](https://lucide.dev) icons (ISC).

Spotifast is an independent project and is not affiliated with Spotify.
Spotify is a trademark of Spotify AB.

Licensed under the [MIT License](LICENSE).
