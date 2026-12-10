The scene got a studio.

Lighting: a warm key light that casts real shadows, a cool fill from the
opposite side, and a close light that puts a gradient across every face, so
the shapes read as solid instead of flat. Edges catch the sky.

Colour: the opening scene is a still life now, warm grey concrete, dark clay,
brushed steel and pale stone, with one saturated red accent. The colour
button still cycles every colour if you want the bright ones.

Backdrop: a studio wall that fades from dark at the top to light at the
horizon, and the floor fades into it, so the scene sits in a place instead
of on a black void.

Framing: the default camera fits every object in the frame on a phone with
room to spare.

Fixed in this build:
- The pyramid was lit from the inside, which made it a flat blue-grey shape.
- The shadow shader declared a type without a precision qualifier. Some
  drivers refuse to compile it and the app then falls back to a flat colour
  screen. It is declared properly now.
- Ambient occlusion no longer leaves diagonal streaks on flat faces or a
  dark blob in the middle of the sphere.

Undo, materials, shapes, camera keys, save and load and the 10 second export
are unchanged and still in.
