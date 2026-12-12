package com.mostafa.scenestudiorust;

/** One line, in the same log the harness already reads. */
public class SceneLog {
    public static void line(String text) {
        android.util.Log.i("SceneStudioRS", "scenestudio:editor: " + text);
    }
}
