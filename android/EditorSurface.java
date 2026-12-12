package com.mostafa.scenestudiorust;

import android.view.Surface;
import android.view.SurfaceHolder;

/**
 * Hands the editor's SurfaceView surface to the native side.
 *
 * The activity's own window surface has never shown a frame on this phone,
 * while ordinary Java views do, so the editor draws into a SurfaceView and the
 * native code creates its EGL surface from this Surface instead. A named class
 * rather than an anonymous one: d8 in this toolchain dies on anonymous classes.
 */
public class EditorSurface implements SurfaceHolder.Callback {
    @Override
    public void surfaceCreated(SurfaceHolder holder) {
        Surface s = holder.getSurface();
        SceneActivity.nativeSurface(s);
    }

    @Override
    public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {
        SceneActivity.nativeSurface(holder.getSurface());
    }

    @Override
    public void surfaceDestroyed(SurfaceHolder holder) {
        SceneActivity.nativeSurface(null);
    }
}
