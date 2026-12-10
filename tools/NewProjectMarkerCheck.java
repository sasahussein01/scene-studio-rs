package com.mostafa.scenestudiorust;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;

/**
 * Runs the new project marker rules on a plain JVM, against the same
 * NewProjectMarker the app ships.
 *
 * The home screen calls clearStale() from onCreate, from onResume and from a
 * launch that is not New Project, and those can all fire for one launch, so
 * the rules are about what the file looks like after each combination rather
 * than about one happy path. Compiled and run by the check, not by the APK
 * build:
 *
 *   java -cp /tmp/ecj.jar org.eclipse.jdt.internal.compiler.batch.Main \
 *       -source 1.8 -target 1.8 -nowarn -classpath android-34/android.jar \
 *       -d /tmp/markerout android/NewProjectMarker.java \
 *       tools/NewProjectMarkerCheck.java
 *   java -cp /tmp/markerout:/tmp/sdk/android-34/android.jar \
 *       com.mostafa.scenestudiorust.NewProjectMarkerCheck
 */
public final class NewProjectMarkerCheck {

    private static int passed;
    private static int failed;

    public static void main(String[] args) throws Exception {
        File root = new File(System.getProperty("java.io.tmpdir"), "marker-check");
        deleteTree(root);

        System.out.println("new project marker: every order the home screen can call it in\n");

        // A fresh process leaves nothing behind, and clearing an absent marker
        // is not an error.
        {
            File dir = dir(root, "empty");
            NewProjectMarker m = new NewProjectMarker(dir);
            m.clearStale();
            m.clearStale();
            m.clearStale();
            check("no marker, cleared three times", !file(dir).exists(), "a marker appeared");
        }

        // New Project: the marker is left, and the launch that follows is
        // allowed to read it even though onCreate and onResume have both run.
        {
            File dir = dir(root, "leave");
            NewProjectMarker m = new NewProjectMarker(dir);
            m.clearStale();
            m.leave();
            check("new project leaves the marker", file(dir).isFile(), "no marker");
            m.clearStale();
            check("the same launch keeps it", file(dir).isFile(), "cleared too early");
            m.clearStale();
            check("and keeps it again", file(dir).isFile(), "cleared too early");
            check("the marker carries a token", read(dir).length() > 8, "empty marker");
        }

        // The editor took it: clearing afterwards does nothing and never
        // brings it back.
        {
            File dir = dir(root, "taken");
            NewProjectMarker m = new NewProjectMarker(dir);
            m.leave();
            file(dir).delete();
            m.paused();
            m.clearStale();
            m.clearStale();
            check("nothing comes back after the editor took it", !file(dir).exists(), "recreated");
        }

        // The editor came back without reading it: the tap is over, so the
        // next launch must not honour it.
        {
            File dir = dir(root, "died");
            NewProjectMarker m = new NewProjectMarker(dir);
            m.leave();
            m.paused();
            m.clearStale();
            check("a tap whose editor never read it is cleared", !file(dir).exists(), "kept");
            m.clearStale();
            check("clearing twice is safe", !file(dir).exists(), "recreated");
        }

        // A marker left by an earlier process is stale by definition.
        {
            File dir = dir(root, "foreign");
            write(file(dir), "a token from another process");
            NewProjectMarker m = new NewProjectMarker(dir);
            m.clearStale();
            check("a marker from another process is cleared", !file(dir).exists(), "kept");
        }

        // An empty marker, as an older build would have left it.
        {
            File dir = dir(root, "emptyfile");
            write(file(dir), "");
            NewProjectMarker m = new NewProjectMarker(dir);
            m.clearStale();
            check("an empty marker is cleared", !file(dir).exists(), "kept");
        }

        // The launch never started: the marker is taken back at once.
        {
            File dir = dir(root, "nostart");
            NewProjectMarker m = new NewProjectMarker(dir);
            m.leave();
            m.discard();
            check("a launch that never started leaves nothing", !file(dir).exists(), "kept");
            m.discard();
            check("discarding twice is safe", !file(dir).exists(), "recreated");
        }

        // Open last scene while a marker is somehow still there: it goes
        // before the editor can read it.
        {
            File dir = dir(root, "openlast");
            write(file(dir), "a token from another process");
            NewProjectMarker m = new NewProjectMarker(dir);
            m.discard();
            check("open last scene never sees a marker", !file(dir).exists(), "kept");
        }

        // One tap, one new project: two taps in a row leave one marker, and the
        // second token is the one on disk.
        {
            File dir = dir(root, "twice");
            NewProjectMarker m = new NewProjectMarker(dir);
            m.leave();
            String first = read(dir);
            m.leave();
            String second = read(dir);
            check("two taps leave one marker", file(dir).isFile(), "no marker");
            check("the second tap wins", !first.equals(second), "the same token twice");
        }

        // Back from the background with the editor still live: the home screen
        // is not resumed, so nothing it does can reach the marker.
        {
            File dir = dir(root, "background");
            NewProjectMarker m = new NewProjectMarker(dir);
            m.leave();
            m.paused();
            // Nothing else runs: the editor is in front, the home screen is
            // stopped. Then the editor reads it.
            check("a paused home screen leaves the marker alone", file(dir).isFile(), "cleared");
            file(dir).delete();
            m.clearStale();
            check("and the editor's read is the only thing that ends it", !file(dir).exists(), "kept");
        }

        System.out.println("\n" + passed + " passed, " + failed + " failed");
        if (failed > 0) {
            System.exit(1);
        }
    }

    private static void check(String what, boolean ok, String detail) {
        if (ok) {
            passed++;
            System.out.println("  ok   " + what);
        } else {
            failed++;
            System.out.println("  FAIL " + what + " (" + detail + ")");
        }
    }

    private static File dir(File root, String tag) {
        File d = new File(root, tag);
        d.mkdirs();
        return d;
    }

    private static File file(File dir) {
        return new File(dir, NewProjectMarker.NAME);
    }

    private static String read(File dir) throws IOException {
        File f = file(dir);
        byte[] bytes = new byte[(int) f.length()];
        java.io.FileInputStream in = new java.io.FileInputStream(f);
        try {
            int n = in.read(bytes);
            return n <= 0 ? "" : new String(bytes, 0, n, "UTF-8");
        } finally {
            in.close();
        }
    }

    private static void write(File f, String text) throws IOException {
        FileOutputStream out = new FileOutputStream(f);
        try {
            out.write(text.getBytes("UTF-8"));
        } finally {
            out.close();
        }
    }

    private static void deleteTree(File f) {
        File[] kids = f.listFiles();
        if (kids != null) {
            for (File kid : kids) {
                deleteTree(kid);
            }
        }
        f.delete();
    }
}
