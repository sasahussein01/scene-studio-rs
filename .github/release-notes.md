A still button. STILL in the second row saves the frame you are looking at as a
PNG, at full screen resolution, into Pictures/Scene Studio in the gallery, and
shows SAVED with the size for a few seconds. It captures the scene only, not the
toolbar, so what you post is the picture and nothing else.

Shadows on big objects are sharp now. The shadow map used to be fitted to a
fixed area much larger than the scene, so a large object got few texels and its
shadow edge stepped. The map now fits what is actually in the scene, which is
several times the texel density for a normal composition, and it refits as
objects move or grow.

Move, turn and size with one and two fingers, from 0.18.0, is unchanged: drag an
object to slide it across the floor, pinch to size it, twist to turn it, one
finger on empty space to orbit, and undo puts it back.

The still is written by the platform's own zlib, so the app carries no image
library and the file stays small.

Still in: the studio light and palette, contact darkening, the one-piece
toolbar, shapes, material presets, colour, delete, camera keys, save and load,
undo, and the 10 second video export.
