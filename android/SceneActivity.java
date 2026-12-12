package com.mostafa.scenestudiorust;

import android.app.Activity;
import android.app.NativeActivity;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.graphics.Color;
import android.graphics.Typeface;
import android.os.Bundle;
import java.io.File;
import java.io.FileWriter;
import java.io.PrintWriter;
import java.io.StringWriter;
import java.text.SimpleDateFormat;
import java.util.Date;
import java.util.Locale;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.SurfaceView;
import android.view.View;
import android.view.ViewGroup;
import android.text.Editable;
import android.text.TextWatcher;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;

/**
 * The native activity, plus a plain view that exists before any of the Rust
 * code runs and says how far startup got.
 *
 * The system splash only goes away when the app draws its first frame, so a
 * startup that hangs shows nothing at all and there is no logcat to read on
 * the phone. This panel is the answer to that: seven lines, one per step, each
 * turning green as it is reached. If the app stops, the last green line names
 * the step. If the native library never loads, the panel is still on screen to
 * say so.
 *
 * It is added before the native entry point is called and re-added on top of
 * the native view afterwards, so it survives whatever the framework does with
 * the content view.
 */
public class SceneActivity extends NativeActivity implements Runnable,
        android.text.TextWatcher, TextView.OnEditorActionListener {
    private static final String TAG = "SceneStudioRS";
    private static final String[] STEPS = {
        "activity up",
        "library loaded",
        "window taken",
        "context made",
        "surface made",
        "renderer built",
        "scene ready",
    };

    // Transparent: the panel must never cover the surface with a fill.
    // Only the words and the title draw over the picture.
    private static final int BG = 0x000B0D12;
    private static final int GREY = 0xFF6B7385;
    private static final int WHITE = 0xFFEDF0F7;
    private static final int GREEN = 0xFF35C46A;
    private static final int RED = 0xFFFF5555;

    private LinearLayout panel;
    /** The read-out. A plain Android view, so it draws whatever GL is doing. */
    private TextView readout;
    private static volatile String pendingReadout;
    // A Toast is drawn by the system in its own window: nothing this activity
    // draws, and no broken GL state, can cover it. It is the one channel that
    // survives the screen being black.
    private static volatile String pendingToast;
    private TextView[] rows;
    private TextView note;
    private final Handler handler = new Handler(Looper.getMainLooper());
    private long startedAt;
    private boolean stopped;

    private native int nativeStage();

    /** The SurfaceView's surface: a Surface when it exists, null when it is gone. */
    static native void nativeSurface(android.view.Surface surface);

    /** What the system bars take, and the display's density. */
    static native void nativeInsets(int left, int top, int right, int bottom, float density);

    /** Called from the surface callback when the Canvas frame cannot be drawn. */
    void noteSurfaceProblem(String what) {
        android.util.Log.e("SceneStudioRS", what);
        life("editor: " + what);
    }

    /** The surface the callback handed over, in words the record can keep. */
    void noteSurfaceFormat(int width, int height, String surface) {
        life("editor: surface " + width + "x" + height + " " + surface);
    }

    // ---------------------------------------------------------------- trace
    // A Java-side record of the editor's life. Java cannot be broken by
    // anything the native side does, so this says exactly how far the framework
    // got even when the native library writes nothing at all.
    void life(String what) {
        String line = new SimpleDateFormat("HH:mm:ss.SSS", Locale.US).format(new Date())
                + " " + what;
        Log.i(TAG, "life: " + line);
        try {
            File f = new File(getFilesDir(), "lifecycle.txt");
            FileWriter w = new FileWriter(f, true);
            w.write(line + "\n");
            w.close();
        } catch (Throwable t) {
            Log.e(TAG, "lifecycle log write failed", t);
        }
    }

    private void lifeThrowable(String what, Throwable t) {
        StringWriter sw = new StringWriter();
        PrintWriter pw = new PrintWriter(sw);
        t.printStackTrace(pw);
        pw.flush();
        life(what + " threw: " + t + "\n" + sw.toString());
    }

    /** Leaves the editor and puts the reason on the home screen: a black screen
     * with nothing to tap is the one thing he must never be left on. */
    private void goHome(String reason) {
        life("leaving the editor: " + reason);
        try {
            Intent intent = new Intent(this, HomeActivity.class);
            intent.putExtra("failure_reason", reason);
            intent.addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP | Intent.FLAG_ACTIVITY_SINGLE_TOP);
            startActivity(intent);
        } catch (Throwable t) {
            lifeThrowable("could not start the home screen", t);
        }
        finish();
    }

    @Override
    protected void onStart() {
        life("onStart");
        super.onStart();
    }

    @Override
    protected void onResume() {
        life("onResume");
        super.onResume();
    }

    @Override
    protected void onPostResume() {
        life("onPostResume");
        super.onPostResume();
    }

    @Override
    public void onWindowFocusChanged(boolean has) {
        life("onWindowFocusChanged " + has);
        super.onWindowFocusChanged(has);
    }

    @Override
    protected void onPause() {
        life("onPause");
        super.onPause();
    }

    @Override
    protected void onStop() {
        life("onStop");
        super.onStop();
    }

    @Override
    protected void onDestroy() {
        life("onDestroy");
        super.onDestroy();
    }

    @Override
    public void surfaceCreated(android.view.SurfaceHolder holder) {
        life("surfaceCreated");
        try {
            super.surfaceCreated(holder);
        } catch (Throwable t) {
            lifeThrowable("surfaceCreated", t);
            goHome("the editor surface could not be created: " + t);
        }
    }

    @Override
    public void surfaceChanged(android.view.SurfaceHolder holder, int format, int w, int h) {
        life("surfaceChanged " + w + "x" + h + " format " + format);
        super.surfaceChanged(holder, format, w, h);
    }

    @Override
    public void surfaceDestroyed(android.view.SurfaceHolder holder) {
        life("surfaceDestroyed");
        super.surfaceDestroyed(holder);
    }

    @Override
    protected void onCreate(Bundle state) {
        life("onCreate entered");
        try {
            ActivityInfo info = getPackageManager().getActivityInfo(
                    getComponentName(), PackageManager.GET_META_DATA);
            String lib = info.metaData == null
                    ? null : info.metaData.getString("android.app.lib_name");
            life("meta-data android.app.lib_name = " + lib);
        } catch (Throwable t) {
            lifeThrowable("meta-data lookup", t);
        }
        // No Java view is attached to this window in this build.
        //
        // A NativeActivity's window surface is the same surface the view
        // hierarchy is drawn into, so a panel added here is drawn over the
        // frames the native side presents: every GL call succeeds, every swap
        // is accepted, and the screen shows the panel's background instead of
        // the frame. The panel is still built, and the step it would have
        // shown is in the lifecycle file and on the home screen, but the
        // window is left to the GL surface alone.
        panel = buildPanel();
        life("editor: no Java views attached, the window belongs to the GL surface");
        startedAt = System.currentTimeMillis();
        try {
            super.onCreate(state);
        } catch (Throwable t) {
            fail("native startup failed", t);
            lifeThrowable("native startup failed", t);
            goHome("the editor could not start: " + t);
            return;
        }
        readout = buildReadout();
        // The editor draws into this view's surface, not into the activity's own
        // window: the Java window path displays correctly on this phone and the
        // activity window path never has.
        try {
            FrameLayout root = new FrameLayout(this);
            // Two surfaces, not one. Canvas and EGL cannot both be producers on
            // the same Surface: on the emulator the EGL surface was refused with
            // EGL_BAD_ALLOC on every attempt once the red Canvas frame had been
            // posted into it. So the red frame goes on its own view, behind, and
            // the GL surface gets a Surface nothing else has touched.
            SurfaceView view = new SurfaceView(this);
            view.getHolder().addCallback(new EditorSurface(this));
            root.addView(view, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.MATCH_PARENT));
            SurfaceView red = new SurfaceView(this);
            red.getHolder().addCallback(new RedSurface(this, red));
            root.addView(red, new FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.MATCH_PARENT));
            // The read-out is a real view on top of the surface this time, and
            // it is attached: the last build built it and never added it, so
            // every update went to a view nobody could see.
            if (readout != null) {
                root.addView(readout, readoutParams());
            }
            setContentView(root);
            life("editor: SurfaceView attached with the read-out above it");
            reportInsets(root);
        } catch (Throwable t) {
            lifeThrowable("SurfaceView", t);
        }
        life("onCreate returned: the native entry point ran without throwing");
        handler.postDelayed(this, 80);
    }

    private TextView buildReadout() {
        TextView v = new TextView(this);
        v.setTextSize(TypedValue.COMPLEX_UNIT_SP, 10);
        v.setTypeface(Typeface.MONOSPACE);
        v.setTextColor(0xFFF4F6FF);
        v.setBackgroundColor(0xE6000000);
        v.setPadding(px(8), px(6), px(8), px(6));
        v.setLineSpacing(px(1), 1.0f);
        v.setText("BUILD " + versionName() + " vc " + versionCode() + "\nSTAGE START");
        return v;
    }

    private ViewGroup.LayoutParams readoutParams() {
        FrameLayout.LayoutParams lp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT);
        // Top right, clear of the splash icon at the top left and of the
        // navigation bar at the foot of the screen.
        lp.gravity = Gravity.TOP | Gravity.END;
        lp.topMargin = px(30);
        lp.rightMargin = px(8);
        return lp;
    }

    /** Called from the native side on its own thread, about four times a
     * second. The text is handed to the UI thread, which is the only thread
     * allowed to touch a view. */
    public void pushReadout(String text) {
        pendingReadout = text;
        handler.post(this);
    }

    /** Shows a Toast. Called from the native thread; the UI thread shows it.
     * The system owns the window, so a black surface cannot hide it. */
    public void toast(String text) {
        pendingToast = text;
        handler.post(this);
    }

    // ---------------------------------------------------------------- typing
    // A real EditText for the title, so typing one is the phone's own typing:
    // his keyboard, his autocorrect, his language. It is added over the scene
    // and removed when he is done; the native side asks for it, reads it and
    // closes it, and never touches a view from its own thread.
    private EditText titleField;
    private volatile String titleText = "";
    private volatile boolean titleOpen;
    private volatile String titleInitial = "";
    // 0 readout, 1 open the title field, 2 close it. The activity is the
    // Runnable, so there are no anonymous classes anywhere in this file: a
    // development build of d8 threw inside its dex writer on the second
    // anonymous class in the file, and the plainest way past a toolchain bug
    // is not to need the shape it cannot compile.
    private volatile int pendingAction;

    /** Shows the field with the current title in it and raises the keyboard.
     * Called from the native thread; everything view-shaped happens on the UI
     * thread. */
    public void openTitleEditor(final String initial) {
        titleInitial = initial == null ? "" : initial;
        pendingAction = 1;
        handler.post(this);
    }

    private void doOpenTitleEditor() {
        {
            {
                if (titleField == null) {
                    titleField = new EditText(SceneActivity.this);
                    titleField.setSingleLine(true);
                    titleField.setImeOptions(EditorInfo.IME_ACTION_DONE);
                    titleField.setInputType(EditorInfo.TYPE_CLASS_TEXT
                            | EditorInfo.TYPE_TEXT_FLAG_CAP_SENTENCES);
                    titleField.setTextSize(TypedValue.COMPLEX_UNIT_SP, 18);
                    titleField.setTextColor(WHITE);
                    titleField.setHintTextColor(GREY);
                    titleField.setHint("TITLE");
                    titleField.setBackgroundColor(0xF210141C);
                    titleField.setPadding(px(14), px(10), px(14), px(10));
                    titleField.addTextChangedListener(this);
                    titleField.setOnEditorActionListener(this);
                    FrameLayout.LayoutParams lp = new FrameLayout.LayoutParams(
                            ViewGroup.LayoutParams.MATCH_PARENT,
                            ViewGroup.LayoutParams.WRAP_CONTENT);
                    lp.gravity = Gravity.BOTTOM;
                    lp.bottomMargin = px(26);
                    lp.leftMargin = px(16);
                    lp.rightMargin = px(16);
                    addContentView(titleField, lp);
                }
                titleField.setText(titleInitial);
                titleText = titleField.getText().toString();
                titleField.setSelection(titleField.getText().length());
                titleField.setVisibility(View.VISIBLE);
                titleField.requestFocus();
                InputMethodManager imm = (InputMethodManager)
                        getSystemService(INPUT_METHOD_SERVICE);
                if (imm != null) {
                    imm.showSoftInput(titleField, InputMethodManager.SHOW_IMPLICIT);
                }
                titleOpen = true;
            }
        }
    }

    // TextWatcher
    public void beforeTextChanged(CharSequence s, int a, int b, int c) { }
    public void onTextChanged(CharSequence s, int a, int b, int c) { }
    public void afterTextChanged(Editable e) { titleText = e.toString(); }

    // TextView.OnEditorActionListener: DONE puts the keyboard away.
    public boolean onEditorAction(TextView v, int action, android.view.KeyEvent e) {
        if (action == EditorInfo.IME_ACTION_DONE) {
            closeTitleEditor();
            return true;
        }
        return false;
    }

    /** What he has typed so far, or null when the field is not open. Safe to
     * call from the native thread: it reads a copy, not the view. */
    public String readTitleEditor() {
        return titleOpen ? titleText : null;
    }

    /** Hides the field and the keyboard. The text stays readable until the
     * next open, so the native side can read it after dismissing. */
    public void closeTitleEditor() {
        pendingAction = 2;
        handler.post(this);
    }

    private void doCloseTitleEditor() {
        {
            {
                if (titleField != null) {
                    InputMethodManager imm = (InputMethodManager)
                            getSystemService(INPUT_METHOD_SERVICE);
                    if (imm != null) {
                        imm.hideSoftInputFromWindow(titleField.getWindowToken(), 0);
                    }
                    titleField.setVisibility(View.GONE);
                }
                titleOpen = false;
            }
        }
    }

    // ---------------------------------------------------------------- music
    // Choosing a track is the system's own file picker, not one drawn in the
    // scene: it is the same picker he knows from every other app, it can reach
    // his music and his downloads, and it gives back a URI the decoder can
    // read. No anonymous classes here - this toolchain's dexer dies on them.
    private static final int REQ_MUSIC = 0x51D;
    private volatile String musicUri;
    private volatile boolean musicPicked;

    /** Opens the system picker for an audio file. Called from the native
     * thread; the intent is started on the UI thread. */
    public void openMusicPicker() {
        pendingAction = 3;
        handler.post(this);
    }

    private void doOpenMusicPicker() {
        musicPicked = false;
        Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT);
        i.addCategory(Intent.CATEGORY_OPENABLE);
        i.setType("audio/*");
        i.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        try {
            startActivityForResult(i, REQ_MUSIC);
        } catch (Throwable t) {
            musicUri = null;
            musicPicked = false;
            fail("no file picker", t);
        }
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        if (request != REQ_MUSIC) {
            super.onActivityResult(request, result, data);
            return;
        }
        if (result != Activity.RESULT_OK || data == null || data.getData() == null) {
            musicUri = null;
            musicPicked = false;
            return;
        }
        Uri uri = data.getData();
        // Keep the grant past this screen: a track chosen now is used when he
        // exports, which can be minutes later.
        try {
            getContentResolver().takePersistableUriPermission(
                    uri, Intent.FLAG_GRANT_READ_URI_PERMISSION);
        } catch (Throwable t) {
            // Not every provider offers a persistable grant; the read grant
            // from the picker still covers this session.
        }
        musicUri = uri.toString();
        musicPicked = true;
    }

    /** The chosen track's URI, or null when he has not chosen one. Safe from
     * the native thread: it reads a copy. */
    public String readMusicUri() {
        return musicPicked ? musicUri : null;
    }

    private int versionCode() {
        try {
            return getPackageManager().getPackageInfo(getPackageName(), 0).versionCode;
        } catch (Throwable t) {
            return 0;
        }
    }

    private int px(float dp) {
        return (int) TypedValue.applyDimension(
                TypedValue.COMPLEX_UNIT_DIP, dp, getResources().getDisplayMetrics());
    }

    private LinearLayout buildPanel() {
        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(BG);
        root.setPadding(px(22), px(34), px(22), px(22));
        root.setGravity(Gravity.TOP);

        TextView title = new TextView(this);
        title.setText("SCENE STUDIO  " + versionName());
        title.setTextColor(WHITE);
        title.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15);
        title.setTypeface(Typeface.MONOSPACE, Typeface.BOLD);
        title.setLetterSpacing(0.12f);
        root.addView(title);

        TextView sub = new TextView(this);
        sub.setText("startup");
        sub.setTextColor(GREY);
        sub.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        sub.setTypeface(Typeface.MONOSPACE);
        sub.setPadding(0, px(2), 0, px(18));
        root.addView(sub);

        rows = new TextView[STEPS.length];
        for (int i = 0; i < STEPS.length; i++) {
            TextView row = new TextView(this);
            row.setText((i + 1) + "   " + STEPS[i]);
            row.setTextColor(GREY);
            row.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
            row.setTypeface(Typeface.MONOSPACE);
            row.setPadding(0, px(5), 0, px(5));
            rows[i] = row;
            root.addView(row);
        }

        note = new TextView(this);
        note.setText("");
        note.setTextColor(GREY);
        note.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        note.setTypeface(Typeface.MONOSPACE);
        note.setPadding(0, px(20), 0, 0);
        root.addView(note);

        return root;
    }

    private String versionName() {
        try {
            return getPackageManager()
                    .getPackageInfo(getPackageName(), 0)
                    .versionName;
        } catch (Throwable t) {
            return "";
        }
    }

    /**
     * The activity is its own runnable. d8 in the build image fails on the
     * class files that inner and anonymous classes produce here, and this
     * needs no second class at all.
     */
    public void run() {
        int action = pendingAction;
        if (action != 0) {
            pendingAction = 0;
            if (action == 1) {
                doOpenTitleEditor();
            } else if (action == 2) {
                doCloseTitleEditor();
            } else {
                doOpenMusicPicker();
            }
            return;
        }
        String toast = pendingToast;
        if (toast != null) {
            pendingToast = null;
            Toast.makeText(this, toast, Toast.LENGTH_LONG).show();
        }
        String text = pendingReadout;
        if (text != null) {
            pendingReadout = null;
            if (readout != null) {
                if (text.length() == 0) {
                    readout.setVisibility(View.GONE);
                } else {
                    readout.setText(text);
                    readout.setVisibility(View.VISIBLE);
                }
            }
        }
        poll();
    }

    private void poll() {
        if (stopped) {
            return;
        }
        int stage;
        try {
            stage = nativeStage();
        } catch (Throwable t) {
            fail("step call failed", t);
            return;
        }
        for (int i = 0; i < rows.length; i++) {
            int n = i + 1;
            rows[i].setTextColor(n < stage ? GREEN : (n == stage ? WHITE : GREY));
        }
        if (stage >= STEPS.length) {
            // The last step is set by the first frame that actually reached
            // the screen, so the panel goes the moment that happens. No timer
            // decides this; the presented frame does.
            rows[STEPS.length - 1].setTextColor(GREEN);
            note.setTextColor(GREEN);
            note.setText("ready");
            stopped = true;
            panel.setVisibility(View.GONE);
            return;
        }
        long waited = System.currentTimeMillis() - startedAt;
        if (waited > 12000L) {
            // Stop asking and leave the screen up: the last line is the
            // evidence, and a screen that keeps changing is not.
            stopped = true;
            note.setTextColor(RED);
            note.setText("stopped at step " + stage + " of " + STEPS.length
                    + " after " + (waited / 1000) + "s. Photograph this screen.");
            return;
        }
        handler.postDelayed(this, 120);
    }

    private void fail(String what, Throwable t) {
        stopped = true;
        for (TextView row : rows) {
            row.setTextColor(GREY);
        }
        String detail = t == null ? "" : (t.getClass().getSimpleName() + ": " + t.getMessage());
        note.setTextColor(RED);
        note.setText(what + "\n" + detail + "\nPhotograph this screen.");
    }

    /**
     * What the system bars take, handed to the native side so the editor's
     * layout can stay out from under them.
     *
     * The layout is computed in the surface's pixels and has never asked the
     * platform what the status bar and the gesture bar cover, so on a real
     * phone the action row sits under the gesture bar: the buttons are drawn
     * there, the system takes the touches, and the screen looks like part of
     * the editor is missing. The emulator has no bars, which is why it never
     * showed.
     *
     * debug.scenestudio.insets ("left,top,right,bottom") overrides the real
     * values, so the emulator can be made to reproduce a phone with bars.
     */
    private void reportInsets(View root) {
        try {
            int l = 0, t = 0, r = 0, b = 0;
            if (root != null && root.getRootWindowInsets() != null) {
                android.view.WindowInsets wi = root.getRootWindowInsets();
                l = wi.getSystemWindowInsetLeft();
                t = wi.getSystemWindowInsetTop();
                r = wi.getSystemWindowInsetRight();
                b = wi.getSystemWindowInsetBottom();
            }
            String forced = null;
            try {
                Class<?> sp = Class.forName("android.os.SystemProperties");
                java.lang.reflect.Method get = sp.getMethod("get", String.class);
                forced = (String) get.invoke(null, "debug.scenestudio.insets");
            } catch (Throwable ignored) {
                forced = null;
            }
            if (forced != null && forced.length() > 0) {
                String[] parts = forced.split(",");
                if (parts.length == 4) {
                    l = Integer.parseInt(parts[0].trim());
                    t = Integer.parseInt(parts[1].trim());
                    r = Integer.parseInt(parts[2].trim());
                    b = Integer.parseInt(parts[3].trim());
                }
            }
            float density = getResources().getDisplayMetrics().density;
            nativeInsets(l, t, r, b, density);
            life("insets: left " + l + " top " + t + " right " + r + " bottom " + b
                    + " density " + density + (forced != null && forced.length() > 0 ? " (forced)" : ""));
        } catch (Throwable e) {
            lifeThrowable("insets", e);
        }
    }
}
