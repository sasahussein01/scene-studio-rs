# Scene Studio RS

A 3D scene editor for Android, written in Rust.

No Java layer, no dex: the APK is a `NativeActivity` plus one native library.
Rendering is GLES 3 through `glow`; the frame goes into a linear HDR target and
is graded by an AgX pass. Video export runs on `MediaCodec`, fed from an EGL
surface, so 1080p H.264 goes from the GPU into the hardware encoder with no
pixel readback.

## What this build does

- Opens straight into a 3D scene: a lit ground grid and primitives.
- One finger drag orbits, two finger pinch zooms.
- The `+` button places another primitive.
- The ring button resets the camera.
- The orange button exports a 6 second 1080p30 MP4 of the camera orbit to the
  app's external files directory (`Android/data/com.mostafa.scenestudiorust/files/`).

## Build

Everything is built in GitHub Actions (`.github/workflows/android.yml`) for
`arm64-v8a` and `armeabi-v7a`, signed with the project release keystore, and
published to the `rust-latest` release.

Locally, for a compile check only:

```
cargo check --target aarch64-linux-android
```

## The Java in this project

The APK is a `NativeActivity` plus a native library, and the only Java is the
small amount that has to be Java: the startup panel, the export service and the
title field. Write it plainly.

- **No anonymous classes and no lambdas.** The dexer this project builds with
  (`d8` from build-tools 34) dies inside its own writer with a
  `NullPointerException` naming the class, instead of telling you it cannot
  compile the shape. `SceneActivity` implements its listeners itself for this
  reason.
- **`d8` gets `--min-api 24`**, the level the app supports. Without it the
  toolchain desugars for API 1 and the same crash can follow.
- The native side never touches a view: it calls a method on the activity and
  reads a copy, as `src/title_editor.rs` does.
