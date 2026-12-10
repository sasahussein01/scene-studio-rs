This build is a launch fix.

0.47.0 could stop on a plain colour instead of the scene on some phones: the
renderer asked the driver for its GL version before the window was ready, the
driver answered nothing, and the app caught that and stayed on the failure
colour. The GL setup now happens once the window surface exists and the context
is current, which is the first moment the driver can answer.

If anything does go wrong at launch, the screen now says which step it was
(PANIC EGL, PANIC RENDERER, PANIC FRAME, SHADER, NO SURFACE and so on), where
in the app it happened, and how far startup got, instead of only a colour.

The video export has options now, top right of the screen.

SIZE cycles the shape of the frame: 16:9 landscape (1920x1080, what every earlier
build made), 9:16 portrait (1080x1920) for a phone, and 1:1 square (1080x1080)
for a feed.

LEN cycles the length: 5, 10 or 20 seconds. Ten is the default.

Both are saved with the scene, so the app remembers what you picked.

Also in: two more shapes (cone and torus), the sun warmth slider, REDO and DUP.

Everything else is unchanged: move, turn and size any object with one and two
fingers, the STILL PNG into the gallery, sharp fitted shadows, the studio palette
and backdrop, the one-piece toolbar, material presets, colour, delete, camera
keys, save and load, undo, and the video export itself.
