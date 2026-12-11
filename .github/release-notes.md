Export quality is a control now. A QUALITY chip next to SIZE and LEN cycles HIGH,
MEDIUM and SMALL, and the bitrate is worked out from the frame and the rate
instead of being a fixed 16 Mbit/s: about 30 Mbit/s at 1080p60 on HIGH, 16 on
MEDIUM, 7.5 on SMALL. The two 1080 shapes now record at 60 frames a second; the
square stays at 30. The choice is saved with the scene.

The diagnostic read-out is no longer furniture. It shows for the first few
seconds of a launch and after that only when something has actually failed: a
GL error, an EGL error, a scene pass that raised an error, or the fallback
renderer. When it is not needed it is hidden completely.
