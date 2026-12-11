This is a read-out build, not a scene build. The scene pass, the models, the
camera and the scene shaders are all switched off behind DIAGNOSTIC in app.rs:
the app draws one solid background and one block of text.

The block carries the device and Android version, GL_RENDERER, GL_VERSION and
the GLSL version exactly as the driver reports them, the EGL config actually
chosen with its colour, depth, stencil, sample and renderable-type numbers, the
surface size, a frame counter that increments every frame, the last GL error,
and the renderer path. The header carries the build.

With no scene draw, a screenshot separates a surface problem from a scene
problem, and the counter turns a flicker into a number.
