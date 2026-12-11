If the full scene shader will not compile or link on the device, or the GLES3
renderer crashes while building, the app now falls back to the simple renderer
and says so in one short line at the top of the screen instead of showing a
black view. The line names the path that is running and why.

The GLES3 scene shader was measured against the limits every GLES3 driver must
guarantee: 6 of 16 texture units, 46 of 224 fragment uniform vectors, 8 of 256
vertex uniform vectors, 5 of 16 vertex attributes, 5 of 15 varyings.
