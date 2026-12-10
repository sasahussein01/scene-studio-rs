package com.mostafa.scenestudiorust;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.util.UUID;

/**
 * The new project marker: the file that tells the editor the tap which started
 * this launch was New Project.
 *
 * A file rather than an intent extra, because the editor is
 * android.app.NativeActivity and there is no Java activity of ours in that
 * process to read an intent. The editor deletes the marker as it starts, so
 * one tap starts one new project.
 *
 * The home screen is the other half of that promise: a marker left by a tap
 * whose editor never reached its startup must not be honoured by a later
 * launch. Presence alone cannot say whether that has happened, because for a
 * moment after the tap the marker is legitimately still there. So the marker
 * carries the token of the launch that wrote it, and the home screen removes
 * only markers whose tap is over: one this process never wrote, or one it
 * wrote before the editor came back without taking it.
 *
 * Every method here is safe to call in any order and any number of times: the
 * home screen calls the clearing one from three lifecycle points, and they can
 * all fire for a single launch.
 */
final class NewProjectMarker {

    static final String NAME = "new_project";

    private final File dir;

    /** The token this process wrote, or null when it wrote none. */
    private String ours;

    /** True once the home screen has been paused since it wrote that token. */
    private boolean paused;

    NewProjectMarker(File dir) {
        this.dir = dir;
    }

    private File file() {
        return new File(dir, NAME);
    }

    /** Leaves the marker for the launch that is about to start. */
    void leave() {
        String token = UUID.randomUUID().toString();
        FileOutputStream out = null;
        try {
            out = new FileOutputStream(file());
            out.write(token.getBytes("UTF-8"));
            ours = token;
            paused = false;
        } catch (IOException e) {
            // Without a marker the editor opens the last scene, which costs a
            // tap but cannot lose anything.
            ours = null;
        } finally {
            close(out);
        }
    }

    /** The home screen was paused, so a launch it started may now be over. */
    void paused() {
        if (ours != null) {
            paused = true;
        }
    }

    /**
     * Removes a marker whose tap is over. Safe from onCreate, onResume and a
     * launch that is not New Project, all firing for one launch.
     */
    void clearStale() {
        File marker = file();
        String token = read(marker);
        if (token == null) {
            // No marker at all: the editor took it, which is the good case.
            ours = null;
            paused = false;
            return;
        }
        if (ours != null && ours.equals(token) && !paused) {
            // Ours, and the launch it belongs to has not been left yet.
            return;
        }
        delete(marker);
        ours = null;
        paused = false;
    }

    /** Takes back the marker this process left, when no launch will read it. */
    void discard() {
        delete(file());
        ours = null;
        paused = false;
    }

    private static void delete(File marker) {
        if (marker.exists() && !marker.delete()) {
            android.util.Log.e("HomeActivity", "could not clear the new project marker");
        }
    }

    /** The marker's token, "" for an empty marker, or null when there is none. */
    private static String read(File marker) {
        FileInputStream in = null;
        try {
            if (!marker.isFile()) {
                return null;
            }
            byte[] bytes = new byte[(int) Math.min(marker.length(), 128)];
            in = new FileInputStream(marker);
            int n = in.read(bytes);
            if (n <= 0) {
                return "";
            }
            return new String(bytes, 0, n, "UTF-8");
        } catch (IOException e) {
            return null;
        } finally {
            close(in);
        }
    }

    private static void close(java.io.Closeable c) {
        if (c != null) {
            try {
                c.close();
            } catch (IOException e) {
                // Nothing left to do about it.
            }
        }
    }
}
