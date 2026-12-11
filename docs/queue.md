# Where the queue stands

Written at the end of the night that produced build A, so the next person (or the
next run) knows what is proved, what is only compiled, and what is waiting on a
phone.

## Shipped and frozen

**Build A - v0.109.0**, commit 8c34356, versionCode 159, sha256
84f89c776f4d46488f2a09751a39d396d72aa70653c0e11e1831a50117bd4a9b.

It is published as a pre-release and it is frozen: later work goes into later
builds. What it is for: finding out whether the app opens, draws and exports on
his phone. There is no audio in it, on purpose.

What it should do on a phone, in the order to check it:

1. Open to the editor in landscape with a scene drawn.
2. For the first eight seconds, three lines at the top left: build and renderer
   path, the scene and its object count, and `FIRST FAILURE NONE`. Anything else
   on that line is the report.
3. Open the panel, frame a shot, press EXPORT. The clip lands in the gallery under
   Movies / Scene Studio, named with the date and time, and the app says where it
   went in a green card for five seconds.
4. PLAY is one button over the whole screen; the title bar says TAP ANYWHERE TO
   STOP while it runs.
5. If anything panics, the screen carries the panic's own words and where it
   happened. If drawing fails, the failure screen says what failed and how far
   startup got, without needing GL.

## Next builds, and what each is for

**Build B - flip `EXPORT_AUDIO` to true.** The muxer writes a test tone as the
audio track. It proves the audio track exists, that the muxer takes it, and that
the track fills the clip. It does not prove his own music. One line to flip, in
`src/export.rs`.

**Build C - flip `EXPORT_OWN_TRACK` to true.** The chosen file is opened through
the resolver, decoded, levelled, encoded to AAC and muxed. Failure shapes to watch
for, in the order they are likely: a hiss or robot warble (encoder configured
wrong), a track that shows zero length or no sound at all (the csd-0 config),
sound that starts in sync and drifts (presentation times), and pitch wrong from
the first second (rate or channel count taken from the wrong place).

**Quiet switch.** `STARTUP_ALWAYS` in `src/app.rs` keeps the launch line on every
start. Flip it to false once A is proven; the line then appears only when
something failed.

## Built but never run on a device

- The whole audio path: `src/track_decode.rs` (decode and encode), the descriptor
  from `mediastore::open_track`, and the muxing in `export.rs`.
- The file picker path that stores a track uri in the scene.
- The keyboard for the title text.
- Export at all: the app has never written a video on a phone.

## Rules that came out of the night

- A const switch guarding a call site can delete the code it guards and still
  build green. Two builds shipped without the audio module that way. After any
  build that touches the export path, check the APK size moved and that the
  module's strings are in `libscenestudio.so`.
- Short string literals are stored as instruction immediates on arm64, so a
  search for a whole word can miss code that is present. The CI check
  (`tools/strings_check.py`) asks only what a search can answer: the Java classes
  in the dex, and the long on-screen strings in the library.
- The harness prints the version from `Cargo.toml`, and the preview refuses to
  draw when `Cargo.toml` and `HEAD` disagree. A frame must never carry a number
  the app would not print.
- No fifth key row. When a control does not fit, something already gives up its
  place. Nothing touched while framing a shot is more than one tap away.
- Never claim a layout without a rendered frame, and a frame that is not the
  app's own drawing is not evidence.

## Waiting on the phone result

Everything in the feature queue - more lights (four now, up from two, in this
build), a bigger object library, and a picker that decodes his own files - is
worth more once the app is known to run. If A comes back black, the next work is
not a feature, it is the launch line's own report.
