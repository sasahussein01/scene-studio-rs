package com.mostafa.scenestudiorust;

import android.app.Activity;
import com.mostafa.scenestudiorust.EditorActivity;
import com.mostafa.scenestudiorust.SceneActivity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.content.res.ColorStateList;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.os.Build;
import android.os.Bundle;
import android.util.Log;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import java.io.File;

/**
 * The home screen, drawn by Android itself: a black Material 3 page with one
 * action, New Project.
 *
 * It exists because the editor is Rust and the editor's screen is a GL
 * surface, and on the phone the GL surface is exactly what has been failing.
 * A home screen drawn by the view system needs no context, no surface and no
 * driver, so it is there whether or not the editor can draw, and it is the
 * first thing he sees instead of a colour.
 *
 * Nothing here is allowed to keep him off the editor. If building this page
 * throws for any reason, the editor is started instead, which is exactly what
 * the app did before this screen existed.
 *
 * Material 3 here means its colour roles, type scale, shape and ripple, built
 * from framework views: the APK is packaged with aapt2 and d8 without Gradle,
 * so there is no Material Components library to depend on.
 */
public class HomeActivity extends Activity implements View.OnClickListener {
    private static final String TAG = "SceneStudioRS";

    /** Material 3 dark roles, with the surface taken to true black as asked. */
    private static final int BLACK = 0xFF000000;
    private static final int ON_SURFACE = 0xFFE6E0E9;
    private static final int ON_VARIANT = 0xFFCAC4D0;
    private static final int PRIMARY = 0xFFD0BCFF;
    private static final int ON_PRIMARY = 0xFF381E72;
    private static final int OUTLINE = 0xFF938F99;
    private static final int FOOT = 0xFF5C5866;
    private static final int RIPPLE = 0x40FFFFFF;

    /**
     * The scene the editor saves as it goes. Its presence is what makes
     * "Open last scene" worth offering.
     */
    private static final String SCENE_FILE = "scene.txt";

    private LinearLayout column;
    // The diagnostics screen: plain views, no GL, no surface. It exists because
    // the editor's window surface is what our GL output swaps into, so anything
    // the editor paints as a view is overwritten sixty times a second. This
    // screen is drawn by the same system that draws this page, which is the one
    // thing on the phone that has never been black.
    private View diagnosticsButton;
    private View copyButton;
    private View backButton;
    private String diagnosticsText = "";
    private boolean showingDiagnostics;
    private View open;
    private View newProject;
    private float dp;
    private NewProjectMarker marker;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        dp = getResources().getDisplayMetrics().density;
        // A marker left by an earlier process is a tap whose editor never
        // reached its startup: honouring it would start an empty project on a
        // launch that did not ask for one.
        marker = new NewProjectMarker(getFilesDir());
        marker.clearStale();
        Window window = getWindow();
        window.setBackgroundDrawableResource(android.R.color.black);
        window.setStatusBarColor(BLACK);
        window.setNavigationBarColor(BLACK);
        try {
            setContentView(build());
        } catch (Throwable t) {
            // A home screen that cannot be built is not worth keeping him off
            // the editor for.
            Log.e(TAG, "home screen failed, opening the editor", t);
            openEditor(false);
        }
    }

    @Override
    protected void onStop() {
        life("HOME onStop");
        super.onStop();
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        // Coming back from a failed editor: the reason arrives on a new intent
        // and the page has to be rebuilt to show it.
        setIntent(intent);
        showingDiagnostics = false;
        setContentView(build());
    }

    @Override
    protected void onStart() {
        super.onStart();
        life("HOME onStart");
        // What the installed APK actually declares, asked of the system rather
        // than read off the manifest: if the editor is not in this list, the
        // button is starting something that is not there.
        try {
            android.content.pm.PackageInfo info = getPackageManager()
                    .getPackageInfo(getPackageName(), PackageManager.GET_ACTIVITIES);
            if (info.activities == null) {
                life("HOME package declares no activities at all");
            } else {
                for (android.content.pm.ActivityInfo a : info.activities) {
                    life("HOME declared activity: " + a.name);
                }
            }
        } catch (Throwable t) {
            lifeThrowable("HOME activity list", t);
        }
        // The last session's trace, if it shows an editor launch that did not
        // complete, goes on the page by itself: he should not have to press a
        // button to report the thing he just saw.
        String unfinished = unfinishedLaunch();
        String library = earlyTail(14);
        if (unfinished != null) {
            showReason(unfinished + "\nThe library's own record:\n\n" + library);
        } else if (library.length() > 0) {
            // Nothing else to show, so the library's last lines go up on their
            // own: the phone is the only place this is readable without a
            // cable, and pressing a button first is one tap too many.
            showReason("The library's record of the last launch:\n\n" + library);
        }
    }

    /**
     * Reads the trace from the last session and returns a sentence when it shows
     * a New Project press whose editor never got as far as onCreate returning.
     */
    private String unfinishedLaunch() {
        try {
            File f = new File(getFilesDir(), "lifecycle.txt");
            if (!f.exists()) {
                return null;
            }
            java.io.BufferedReader r = new java.io.BufferedReader(new java.io.FileReader(f));
            java.util.ArrayList<String> lines = new java.util.ArrayList<String>();
            String line;
            while ((line = r.readLine()) != null) {
                lines.add(line);
            }
            r.close();
            int press = -1;
            int created = -1;
            for (int i = 0; i < lines.size(); i++) {
                if (lines.get(i).contains("HOME pressing")) {
                    press = i;
                    created = -1;
                }
                if (lines.get(i).contains("onCreate returned")) {
                    created = i;
                }
            }
            if (press < 0 || created > press) {
                return null;
            }
            StringBuilder b = new StringBuilder();
            b.append("The last New Project did not open the editor.\n\n");
            for (int i = Math.max(0, press - 2); i < lines.size(); i++) {
                b.append(lines.get(i)).append('\n');
            }
            b.append("\nFull record is on the Diagnostics screen.");
            return b.toString();
        } catch (Throwable t) {
            Log.e(TAG, "could not read the previous trace", t);
            return null;
        }
    }

    @Override
    protected void onPause() {
        life("HOME onPause");
        super.onPause();
        // The editor may be starting: from here a marker this screen left can
        // be one the editor never read.
        if (marker != null) {
            marker.paused();
        }
    }

    @Override
    protected void onResume() {
        life("HOME onResume");
        super.onResume();
        // Coming back from the editor: a scene may exist now that did not. A
        // marker still here after that round trip is one the editor never
        // acted on, so it goes before anything else can read it.
        if (marker != null) {
            marker.clearStale();
        }
        if (open != null) {
            open.setVisibility(hasScene() ? View.VISIBLE : View.GONE);
        }
    }

    /** The screen, as views. */
    private View build() {
        ScrollView scroll = new ScrollView(this);
        scroll.setBackgroundColor(BLACK);
        scroll.setFillViewport(true);

        column = new LinearLayout(this);
        column.setOrientation(LinearLayout.VERTICAL);
        // Centred as a block, so a tall phone does not leave the page hanging
        // off the top and a short one scrolls instead of clipping.
        column.setGravity(Gravity.CENTER_HORIZONTAL | Gravity.CENTER_VERTICAL);
        // A phone on its side has little height to give: a shorter screen gets
        // tighter margins so the whole page still lands without scrolling.
        int heightDp = Math.round(getResources().getDisplayMetrics().heightPixels / dp);
        boolean shortScreen = heightDp < 420;
        int pad = px(shortScreen ? 16 : 24);
        column.setPadding(pad, pad, pad, pad);
        scroll.addView(column, new ScrollView.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        // A column of text wider than about 480dp stops reading as one thing,
        // so the content is centred in a band that width at most, and the band
        // follows the screen down to a narrow phone.
        int screen = getResources().getDisplayMetrics().widthPixels;
        int band = Math.min(screen - px(48), px(480));

        TextView wordmark = label("SCENE STUDIO", 30, ON_SURFACE, true);
        wordmark.setLetterSpacing(0.12f);
        add(wordmark, band, ViewGroup.LayoutParams.WRAP_CONTENT, 0);

        String reason = getIntent() == null ? null
                : getIntent().getStringExtra("failure_reason");
        if (reason != null && reason.length() > 0) {
            // The editor failed and sent him here. This is the only screen that
            // cannot be black, so the reason goes on it in plain words.
            TextView failed = label("The editor did not open.\n" + reason, 13, 0xFFFF8A80, false);
            failed.setTextIsSelectable(true);
            add(failed, band, ViewGroup.LayoutParams.WRAP_CONTENT, 12);
        }

        TextView subtitle = label("Build a room. Light it. Export it.", 15, ON_VARIANT, false);
        add(subtitle, band, ViewGroup.LayoutParams.WRAP_CONTENT, 8);

        newProject = pill("New Project", true, true);
        newProject.setOnClickListener(this);
        add(newProject, band, px(60), shortScreen ? 20 : 32);

        open = pill("Open last scene", false, false);
        open.setOnClickListener(this);
        open.setVisibility(hasScene() ? View.VISIBLE : View.GONE);
        add(open, band, px(56), 12);

        TextView foot = label("Scene Studio RS   " + version(), 12, FOOT, false);
        add(foot, band, ViewGroup.LayoutParams.WRAP_CONTENT, shortScreen ? 14 : 36);

        diagnosticsButton = pill("Diagnostics", false, false);
        diagnosticsButton.setOnClickListener(this);
        add(diagnosticsButton, band, px(48), 10);
        return scroll;
    }

    /**
     * The two buttons. One listener rather than a class per button: the app is
     * dexed by d8 from build-tools 34, and its anonymous classes are the one
     * shape of class it has choked on, so the screen keeps to named code.
     */
    @Override
    public void onClick(View v) {
        if (v == diagnosticsButton) {
            showDiagnostics();
            return;
        }
        if (v == copyButton) {
            copyDiagnostics();
            return;
        }
        if (v == backButton) {
            showingDiagnostics = false;
            setContentView(build());
            return;
        }
        openEditor(v == newProject);
    }

    /**
     * What this build is, what this phone says about GL, whether the editor's
     * own shaders compile here, and the last lines of the native log - all of
     * it as text he can copy and paste.
     */
    private void showDiagnostics() {
        showingDiagnostics = true;
        StringBuilder text = new StringBuilder();
        text.append("Scene Studio RS ").append(version()).append("\n");
        text.append("versionCode ").append(versionCode()).append("\n");
        text.append("Android ").append(Build.VERSION.RELEASE)
                .append(" (SDK ").append(Build.VERSION.SDK_INT).append(")\n");
        text.append("ABIs ").append(join(Build.SUPPORTED_ABIS)).append("\n");
        text.append("device ").append(Build.MANUFACTURER).append(" ").append(Build.MODEL).append("\n");
        text.append("\n-- the library's own record, from load --\n");
        text.append(earlyTail(0));
        text.append("\n-- where that record was looked for --\n");
        text.append(earlyPaths());
        text.append("\n-- Java lifecycle of the editor --\n");
        text.append(readLifecycle());
        text.append("\n-- from the native library --\n");
        if (loadError != null) {
            text.append("library did not load: ").append(loadError).append("\n");
            diagnosticsText = text.toString();
        }
        try {
            if (loadError != null) {
                throw new UnsatisfiedLinkError(loadError);
            }
            String native_ = nativeDiagnostics();
            if (native_ == null) {
                text.append("native report returned nothing\n");
            } else {
                text.append(native_);
            }
        } catch (Throwable t) {
            // The loader's own words, which is the whole reason this screen
            // exists when the library will not load.
            text.append("library did not load: ").append(t.toString()).append("\n");
            text.append("message: ").append(String.valueOf(t.getMessage())).append("\n");
        }
        diagnosticsText = text.toString();

        ScrollView scroll = new ScrollView(this);
        scroll.setBackgroundColor(BLACK);
        LinearLayout col = new LinearLayout(this);
        col.setOrientation(LinearLayout.VERTICAL);
        int pad = px(16);
        col.setPadding(pad, pad, pad, pad);
        scroll.addView(col);

        TextView head = label("DIAGNOSTICS", 18, ON_SURFACE, true);
        col.addView(head, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        TextView body = label(diagnosticsText, 11, ON_VARIANT, false);
        body.setTypeface(Typeface.MONOSPACE);
        body.setTextIsSelectable(true);
        LinearLayout.LayoutParams bp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        bp.topMargin = px(12);
        col.addView(body, bp);

        copyButton = pill("Copy all of this", true, true);
        copyButton.setOnClickListener(this);
        LinearLayout.LayoutParams cp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, px(56));
        cp.topMargin = px(16);
        col.addView(copyButton, cp);

        backButton = pill("Back", false, false);
        backButton.setOnClickListener(this);
        LinearLayout.LayoutParams bkp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, px(48));
        bkp.topMargin = px(10);
        col.addView(backButton, bkp);

        TextView hint = label("Copy, then paste it in the chat.", 12, FOOT, false);
        LinearLayout.LayoutParams hp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        hp.topMargin = px(12);
        col.addView(hint, hp);

        setContentView(scroll);
    }

    private void copyDiagnostics() {
        ClipboardManager cm = (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
        if (cm != null) {
            cm.setPrimaryClip(ClipData.newPlainText("Scene Studio diagnostics", diagnosticsText));
            if (copyButton instanceof ViewGroup) {
                ViewGroup group = (ViewGroup) copyButton;
                for (int i = 0; i < group.getChildCount(); i++) {
                    View child = group.getChildAt(i);
                    if (child instanceof TextView) {
                        ((TextView) child).setText("Copied");
                    }
                }
            }
        }
    }

    /** The editor's Java-side trace, written by SceneActivity as it goes. */
    /**
     * The library's own file, written from its first instruction, before it has
     * been told where anything is. The last `n` lines, or all of them when n is
     * zero or less.
     */
    private String earlyTail(int n) {
        File internal = new File(getFilesDir(), "early.txt");
        String out = readTail(internal, n);
        if (out.length() > 0) {
            return out;
        }
        String[] external = externalEarlyPaths();
        for (int i = 0; i < external.length; i++) {
            out = readTail(new File(external[i]), n);
            if (out.length() > 0) {
                return out;
            }
        }
        return "";
    }

    /** Every place the library may have put that file, with what is there. */
    private String earlyPaths() {
        StringBuilder b = new StringBuilder();
        b.append("internal ").append(new File(getFilesDir(), "early.txt").getAbsolutePath());
        b.append(" ").append(describeFile(new File(getFilesDir(), "early.txt"))).append("\n");
        String[] external = externalEarlyPaths();
        for (int i = 0; i < external.length; i++) {
            b.append("external ").append(external[i]);
            b.append(" ").append(describeFile(new File(external[i]))).append("\n");
        }
        return b.toString();
    }

    private String[] externalEarlyPaths() {
        java.util.ArrayList<String> out = new java.util.ArrayList<String>();
        File dir = getExternalFilesDir(null);
        if (dir != null) {
            out.add(new File(dir, "early.txt").getAbsolutePath());
        }
        out.add("/storage/emulated/0/Android/data/com.mostafa.scenestudiorust/files/early.txt");
        return out.toArray(new String[0]);
    }

    private String describeFile(File f) {
        if (!f.exists()) {
            return "does not exist";
        }
        return f.length() + " bytes";
    }

    private String readTail(File f, int n) {
        try {
            if (!f.exists()) {
                return "";
            }
            java.io.BufferedReader r = new java.io.BufferedReader(new java.io.FileReader(f));
            java.util.ArrayList<String> lines = new java.util.ArrayList<String>();
            String line;
            while ((line = r.readLine()) != null) {
                lines.add(line);
            }
            r.close();
            if (lines.isEmpty()) {
                return "(the file exists but is empty)\n";
            }
            int from = 0;
            if (n > 0 && lines.size() > n) {
                from = lines.size() - n;
            }
            StringBuilder b = new StringBuilder();
            for (int i = from; i < lines.size(); i++) {
                b.append(lines.get(i)).append('\n');
            }
            return b.toString();
        } catch (Throwable t) {
            Log.e(TAG, "could not read the library record", t);
            return "(could not read " + f.getAbsolutePath() + ": " + t + ")\n";
        }
    }

    private String readLifecycle() {
        try {
            File f = new File(getFilesDir(), "lifecycle.txt");
            if (!f.exists()) {
                return "(no lifecycle file: the editor activity was never created)\n";
            }
            java.io.BufferedReader r = new java.io.BufferedReader(new java.io.FileReader(f));
            StringBuilder b = new StringBuilder();
            String line;
            while ((line = r.readLine()) != null) {
                b.append(line).append('\n');
            }
            r.close();
            if (b.length() == 0) {
                return "(the lifecycle file is empty)\n";
            }
            return b.toString();
        } catch (Throwable t) {
            return "(could not read the lifecycle file: " + t + ")\n";
        }
    }

    private static String join(String[] parts) {
        StringBuilder b = new StringBuilder();
        for (int i = 0; i < parts.length; i++) {
            if (i > 0) {
                b.append(", ");
            }
            b.append(parts[i]);
        }
        return b.toString();
    }

    /** Loaded here too: the home screen asks the library for its report, and a
     * plain Activity does not load it the way NativeActivity does. The error is
     * kept, because "the library would not load" is one of the things this
     * screen exists to say. */
    private static String loadError;

    static {
        try {
            System.loadLibrary("scenestudio");
        } catch (Throwable t) {
            loadError = t.toString();
            Log.e(TAG, "library did not load on the home screen", t);
        }
    }

    private int versionCode() {
        try {
            PackageInfo info = getPackageManager().getPackageInfo(getPackageName(), 0);
            if (Build.VERSION.SDK_INT >= 28) {
                return (int) info.getLongVersionCode();
            }
            return info.versionCode;
        } catch (Throwable t) {
            return -1;
        }
    }

    private native String nativeDiagnostics();

    private void add(View v, int width, int height, float topDp) {
        LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(width, height);
        p.topMargin = px(topDp);
        column.addView(v, p);
    }

    private TextView label(String s, float size, int colour, boolean bold) {
        TextView t = new TextView(this);
        t.setText(s);
        t.setTextSize(TypedValue.COMPLEX_UNIT_SP, size);
        t.setTextColor(colour);
        t.setIncludeFontPadding(false);
        if (bold) {
            t.setTypeface(t.getTypeface(), Typeface.BOLD);
        }
        return t;
    }

    /**
     * A pill: filled for the primary action, outlined for the secondary one,
     * which is the Material 3 pair. The ripple is the state layer, so the whole
     * shape lights up under a finger instead of the label flickering.
     */
    private LinearLayout pill(String text, boolean primary, boolean plus) {
        int labelColour = primary ? ON_PRIMARY : ON_SURFACE;
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.CENTER);
        row.setClickable(true);
        row.setFocusable(true);
        if (plus) {
            TextView sign = label("+", primary ? 19 : 17, labelColour, true);
            LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            lp.rightMargin = px(10);
            row.addView(sign, lp);
        }
        row.addView(label(text, primary ? 16 : 15, labelColour, primary));

        GradientDrawable shape = new GradientDrawable();
        shape.setShape(GradientDrawable.RECTANGLE);
        if (primary) {
            shape.setColor(PRIMARY);
            shape.setCornerRadius(px(30));
        } else {
            shape.setColor(0x00000000);
            shape.setCornerRadius(px(28));
            shape.setStroke(Math.max(1, px(1)), OUTLINE);
        }
        row.setBackground(new RippleDrawable(ColorStateList.valueOf(RIPPLE), shape, null));
        return row;
    }

    /** True when the editor has a scene saved on disk worth going back to. */
    private boolean hasScene() {
        File f = new File(getFilesDir(), SCENE_FILE);
        return f.isFile() && f.length() > 0;
    }

    /**
     * Starts the editor. New Project leaves a marker for the launch that
     * follows and takes it back if that launch never starts, so a launch that
     * fails cannot change what the next launch does. Any other launch throws
     * the marker away first: it means "the tap that started this launch was
     * New Project", and a launch that was not must never read it.
     */
    private void openEditor(boolean newProject) {
        if (newProject) {
            marker.leave();
        } else {
            marker.discard();
        }
        // The launch itself, logged before and after: the last trace said the
        // editor activity was never created, so what the button does is now the
        // thing under test, not anything inside the editor.
        // The Java editor is the shipping one now: real views, real insets.
        Intent intent = new Intent(this, EditorActivity.class);
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TOP);
        life("HOME pressing " + (newProject ? "New Project" : "Open last scene"));
        life("HOME intent component=" + intent.getComponent()
                + " class=" + SceneActivity.class.getName()
                + " flags=0x" + Integer.toHexString(intent.getFlags())
                + " resolved=" + intent.resolveActivity(getPackageManager()));
        try {
            startActivity(intent);
            life("HOME startActivity returned normally");
        } catch (Throwable t) {
            marker.discard();
            lifeThrowable("HOME startActivity threw", t);
            showReason("the editor would not start: " + t);
        }
    }

    /** A Java-side record of this screen's life too, in the same file the
     * editor writes, so one paste carries both. */
    private void life(String what) {
        String line = new java.text.SimpleDateFormat("HH:mm:ss.SSS", java.util.Locale.US)
                .format(new java.util.Date()) + " " + what;
        Log.i(TAG, "life: " + line);
        try {
            java.io.FileWriter w = new java.io.FileWriter(new File(getFilesDir(), "lifecycle.txt"), true);
            w.write(line + "\n");
            w.close();
        } catch (Throwable t) {
            Log.e(TAG, "lifecycle write failed", t);
        }
    }

    private void lifeThrowable(String what, Throwable t) {
        java.io.StringWriter sw = new java.io.StringWriter();
        java.io.PrintWriter pw = new java.io.PrintWriter(sw);
        t.printStackTrace(pw);
        pw.flush();
        life(what + ": " + t + "\n" + sw.toString());
    }

    /** Puts a line of text at the top of the page, in red, selectable. */
    private void showReason(String reason) {
        try {
            LinearLayout col = new LinearLayout(this);
            col.setOrientation(LinearLayout.VERTICAL);
            int pad = px(20);
            col.setPadding(pad, pad, pad, pad);
            TextView head = label("Something went wrong", 18, 0xFFFF8A80, true);
            col.addView(head);
            TextView body = label(reason, 13, ON_SURFACE, false);
            body.setTextIsSelectable(true);
            LinearLayout.LayoutParams bp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            bp.topMargin = px(12);
            col.addView(body, bp);
            View back = pill("Back", true, false);
            back.setOnClickListener(this);
            backButton = back;
            LinearLayout.LayoutParams bkp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, px(56));
            bkp.topMargin = px(16);
            col.addView(back, bkp);
            ScrollView scroll = new ScrollView(this);
            scroll.setBackgroundColor(BLACK);
            scroll.addView(col);
            setContentView(scroll);
        } catch (Throwable t) {
            Log.e(TAG, "could not show the reason", t);
        }
    }

    private String version() {
        try {
            return getPackageManager().getPackageInfo(getPackageName(), 0).versionName;
        } catch (Exception e) {
            return "";
        }
    }

    private int px(float dpValue) {
        return (int) TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, dpValue,
                getResources().getDisplayMetrics());
    }
}
