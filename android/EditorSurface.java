package com.mostafa.scenestudiorust;

import android.graphics.Canvas;
import android.graphics.Color;
import android.view.Surface;
import android.view.SurfaceHolder;

/**
 * The SurfaceView the editor draws into.
 *
 * Before the native side gets the surface, one frame is filled solid red
 * through the ordinary Canvas path. That is the test that settles the whole
 * question without GL: if red shows, the surface, the view, the layer and the
 * compositor are all fine and the fault is specific to our EGL buffers; if red
 * does not show, the layer is the problem and GL was never the suspect.
 *
 * The surface is handed over immediately; the native side holds the red frame
 * on screen for two seconds before it puts its EGL surface on, so the red is
 * seen and then replaced rather than replaced instantly.
 *
 * A named class rather than an anonymous one: d8 in this toolchain dies on
 * anonymous classes.
 */
public class EditorSurface implements SurfaceHolder.Callback {
    private final SceneActivity owner;

    EditorSurface(SceneActivity owner) {
        this.owner = owner;
    }

    @Override
    public void surfaceCreated(SurfaceHolder holder) {
        // A SurfaceView is translucent by default (format -3), which gives the
        // buffer an alpha channel and makes an opaque EGL config refuse it. The
        // editor has nothing behind it, so the surface is opaque.
        try {
            holder.setFormat(android.graphics.PixelFormat.OPAQUE);
        } catch (Throwable t) {
            owner.noteSurfaceProblem("setFormat OPAQUE failed: " + t);
        }
        owner.noteSurfaceFormat(holder.getSurfaceFrame().width(),
                holder.getSurfaceFrame().height(), holder.getSurface().toString());
        paintRed(holder);
        SceneActivity.nativeSurface(holder.getSurface());
    }

    @Override
    public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {
        paintRed(holder);
        SceneActivity.nativeSurface(holder.getSurface());
    }

    @Override
    public void surfaceDestroyed(SurfaceHolder holder) {
        SceneActivity.nativeSurface(null);
    }

    /** One red frame through Canvas: no GL anywhere in this. */
    private void paintRed(SurfaceHolder holder) {
        Canvas c = null;
        try {
            c = holder.lockCanvas();
            if (c != null) {
                c.drawColor(Color.RED);
            }
        } catch (Throwable t) {
            owner.noteSurfaceProblem("canvas red frame failed: " + t);
        } finally {
            if (c != null) {
                try {
                    holder.unlockCanvasAndPost(c);
                } catch (Throwable t) {
                    owner.noteSurfaceProblem("canvas post failed: " + t);
                }
            }
        }
    }
}
