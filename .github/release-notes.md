The startup probe colour is gone: there is no green anywhere in the app's own
drawing at any time. Every frame clears the buffer it is about to draw and swap
to one fixed dark colour before anything else, so two buffers cannot show two
different backgrounds.

Two small lines sit at the top left of every screen: the build number, read from
the package version, and the renderer path in use, GLES3 or SIMPLE. A screenshot
answers both questions. The panic screen carries the same build line first.

The version shown in the header is now the real package version instead of a
hardcoded string that had drifted to 0.47.3.
