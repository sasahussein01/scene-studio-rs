A frame that panics no longer loops. It is retried once with the shadow pass,
the shadow map and the contact-shadow table switched off; if that draws, the
app keeps drawing that way and says so in one line. A second panic stops the
scene and puts the panic's own first lines on the screen with a line asking for
a screenshot.

The startup probe colour is painted once per launch and never again, and the
renderer is built at most once per surface.

Every map unit now has a complete 1x1 texture bound and every sampler is
assigned its unit before anything is drawn, so a shape with no maps cannot
sample whatever was left on unit 0.
