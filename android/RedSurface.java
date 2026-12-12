package com.mostafa.scenestudiorust;

import android.graphics.Canvas;
import android.graphics.Color;
import android.os.Handler;
import android.os.Looper;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.View;

/**
 * The red frame, on its own SurfaceView, above the GL one.
 *
 * It is a separate Surface on purpose. Canvas and EGL cannot both be producers
 * on the same Surface: on the emulator every eglCreateWindowSurface on a
 * Surface that had already been drawn into with lockCanvas failed with
 * EGL_BAD_ALLOC. So this view shows the red, and the GL view underneath keeps a
 * Surface nothing else has touched.
 *
 * After two and a half seconds this view hides itself, which uncovers whatever
 * the GL path put on its own surface.
 *
 * Named classes only: d8 in this toolchain dies on anonymous ones.
 */
public class RedSurface implements SurfaceHolder.Callback {
    private final SceneActivity owner;
    private final SurfaceView view;
    private final Handler handler = new Handler(Looper.getMainLooper());

    RedSurface(SceneActivity owner, SurfaceView view) {
        this.owner = owner;
        this.view = view;
    }

    @Override
    public void surfaceCreated(SurfaceHolder holder) {
        paintRed(holder);
        handler.postDelayed(new Hide(view), 2500);
    }

    @Override
    public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {
        paintRed(holder);
    }

    @Override
    public void surfaceDestroyed(SurfaceHolder holder) {
        handler.removeCallbacksAndMessages(null);
    }

    private void paintRed(SurfaceHolder holder) {
        Canvas c = null;
        try {
            c = holder.lockCanvas();
            if (c != null) {
                c.drawColor(Color.RED);
            }
        } catch (Throwable t) {
            owner.noteSurfaceProblem("red frame failed: " + t);
        } finally {
            if (c != null) {
                try {
                    holder.unlockCanvasAndPost(c);
                } catch (Throwable t) {
                    owner.noteSurfaceProblem("red frame post failed: " + t);
                }
            }
        }
    }

    private static final class Hide implements Runnable {
        private final SurfaceView target;

        Hide(SurfaceView target) {
            this.target = target;
        }

        @Override
        public void run() {
            target.setVisibility(View.GONE);
        }
    }
}
