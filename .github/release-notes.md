The floor grid fades with distance on the GLES2 fallback too, so the far floor
stops turning into a moire band on a driver that refuses a GLES3 context. The
GLES3 path already did this.

The harness renders the demo scene the way the app draws it: the app's camera
pose, the floor from the same shader numbers, and a scene pass the export path
can be checked against.
