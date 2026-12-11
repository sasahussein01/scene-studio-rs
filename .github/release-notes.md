The present path is fixed. eglSwapBuffers is checked: a failed swap takes the
surface down and reattaches instead of drawing into a dead one. The old surface
is destroyed before a new one is attached. The window's buffer geometry is set
once, before any surface exists on it, never inside the attach retry. Painting
the startup screen and attaching a surface are now decided together for the
whole pass, so they can never both touch the window in one iteration.
eglSwapInterval(1) is asked for explicitly and its result logged.

The startup panel no longer covers the surface with an opaque fill, and it is
hidden by the first frame that actually presented rather than by a timer.

The scene is back on. One small line at the foot of the screen carries the
build, the renderer path, the frame count and the last GL and EGL errors. If the
scene pass raises a GL error, that error is drawn on the screen in place of the
scene.
