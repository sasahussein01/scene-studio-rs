The read-out is no longer drawn by GL. It is an Android TextView in the
activity's own view tree, added in onCreate before any native work, kept as the
topmost child, and never removed or hidden. It shows the build, the last native
stage reached, the GL renderer, version and GLSL, the chosen EGL config, the
surface size, frames actually presented, and the last GL and EGL errors. Every
line is also written to logcat, so a black screen still leaves a record.

The present path is fixed: eglSwapBuffers is checked and a failed swap tears the
surface down and reattaches, the old surface is destroyed before a new one is
attached, the window's buffer geometry is set once before any surface exists,
painting and attaching are exclusive for the whole pass, and eglSwapInterval(1)
is asked for explicitly.
