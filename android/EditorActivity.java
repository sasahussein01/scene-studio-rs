package com.mostafa.scenestudiorust;

import android.app.Activity;
import android.graphics.Color;
import android.graphics.Typeface;
import android.os.Bundle;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;

/**
 * The editor, in Java with real Android views.
 *
 * The scene is drawn by SceneView into a SurfaceView; everything else - the
 * title bar, the keys, the action row - is a view, so insets, hit testing, text
 * sizing and scrolling are the platform's job instead of ours. The scene lives
 * in one Scene object and the views read it and change it; nothing is mirrored.
 */
public class EditorActivity extends Activity implements View.OnClickListener {
    private Scene scene;
    private SceneView view;
    private TextView status;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        scene = new Scene();
        scene.addDefaultRoom();

        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(Color.rgb(14, 17, 22));

        // The title bar.
        LinearLayout bar = new LinearLayout(this);
        bar.setOrientation(LinearLayout.HORIZONTAL);
        bar.setGravity(Gravity.CENTER_VERTICAL);
        bar.setBackgroundColor(Color.rgb(10, 12, 16));
        TextView title = new TextView(this);
        title.setText("SCENE STUDIO");
        title.setTextColor(Color.rgb(240, 244, 255));
        title.setTypeface(Typeface.DEFAULT_BOLD);
        title.setTextSize(TypedValue.COMPLEX_UNIT_SP, 18);
        title.setPadding(dp(16), dp(12), dp(8), dp(12));
        bar.addView(title, new LinearLayout.LayoutParams(0,
                ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        status = new TextView(this);
        status.setTextColor(Color.rgb(150, 165, 190));
        status.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        status.setPadding(dp(8), dp(12), dp(16), dp(12));
        bar.addView(status, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        root.addView(bar, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        // The scene.
        FrameLayout stage = new FrameLayout(this);
        view = new SceneView(this, scene);
        stage.addView(view, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        root.addView(stage, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));

        // The action row: the keys he taps while framing a shot.
        LinearLayout keys = new LinearLayout(this);
        keys.setOrientation(LinearLayout.HORIZONTAL);
        keys.setBackgroundColor(Color.rgb(10, 12, 16));
        keys.setPadding(dp(6), dp(6), dp(6), dp(6));
        addKey(keys, "ADD", Scene.ACTION_ADD);
        addKey(keys, "COLOR", Scene.ACTION_COLOR);
        addKey(keys, "DEL", Scene.ACTION_DELETE);
        addKey(keys, "RESET", Scene.ACTION_RESET);
        addKey(keys, "EXPORT", Scene.ACTION_EXPORT);
        root.addView(keys, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        setContentView(root);

        // The system bars are the platform's to report, and the padding is the
        // platform's to apply: the layout then cannot sit under the status bar
        // or the gesture bar whatever the phone does.
        final View content = root;
        content.setOnApplyWindowInsetsListener(new InsetsApplier(this));

        String forced = forcedInsets();
        if (forced != null) {
            // The emulator has no system bars, so a phone's screen can only be
            // reproduced here by forcing them. "left,top,right,bottom".
            String[] p = forced.split(",");
            if (p.length == 4) {
                content.setPadding(parse(p[0]), parse(p[1]), parse(p[2]), parse(p[3]));
            }
        }
        updateStatus();
        SceneLog.line("editor: views attached, scene " + scene.objects.size() + " objects");
    }

    private static int parse(String s) {
        try {
            return Integer.parseInt(s.trim());
        } catch (Throwable t) {
            return 0;
        }
    }

    /** debug.scenestudio.insets, so the emulator can reproduce a phone. */
    private static String forcedInsets() {
        try {
            Class<?> sp = Class.forName("android.os.SystemProperties");
            java.lang.reflect.Method get = sp.getMethod("get", String.class);
            String v = (String) get.invoke(null, "debug.scenestudio.insets");
            if (v != null && v.length() > 0) {
                return v;
            }
        } catch (Throwable ignored) {
        }
        return null;
    }

    private void addKey(LinearLayout row, String label, final int action) {
        Button b = new Button(this);
        b.setText(label);
        b.setAllCaps(false);
        b.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        b.setTag(Integer.valueOf(action));
        b.setOnClickListener(this);
        LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(0,
                dp(64), 1f);
        p.setMargins(dp(4), 0, dp(4), 0);
        row.addView(b, p);
    }

    private int dp(int value) {
        return (int) (value * getResources().getDisplayMetrics().density + 0.5f);
    }

    @Override
    public void onClick(View v) {
        Object tag = v.getTag();
        int action = tag instanceof Integer ? ((Integer) tag).intValue() : 0;
        scene.apply(action);
        SceneLog.line("editor: key " + action + ", " + scene.objects.size() + " objects");
        updateStatus();
        if (view != null) {
            view.requestRender();
        }
    }

    private void updateStatus() {
        if (status == null) {
            return;
        }
        int n = scene.objects.size();
        status.setText(n == 1 ? "1 OBJECT" : n + " OBJECTS");
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (view != null) {
            view.onResume();
        }
    }

    @Override
    protected void onPause() {
        super.onPause();
        if (view != null) {
            view.onPause();
        }
    }

    /**
     * The system bars, applied as padding on the content view.
     *
     * A named class rather than an anonymous one: this toolchain's d8 refuses
     * anonymous classes and lambdas, and that has cost a build before.
     */
    static class InsetsApplier implements View.OnApplyWindowInsetsListener {
        private final EditorActivity owner;

        InsetsApplier(EditorActivity owner) {
            this.owner = owner;
        }

        @Override
        public WindowInsets onApplyWindowInsets(View v, WindowInsets insets) {
            v.setPadding(insets.getSystemWindowInsetLeft(),
                    insets.getSystemWindowInsetTop(),
                    insets.getSystemWindowInsetRight(),
                    insets.getSystemWindowInsetBottom());
            owner.updateStatus();
            SceneLog.line("insets: applied left " + insets.getSystemWindowInsetLeft()
                    + " top " + insets.getSystemWindowInsetTop()
                    + " right " + insets.getSystemWindowInsetRight()
                    + " bottom " + insets.getSystemWindowInsetBottom());
            return insets;
        }
    }
}
