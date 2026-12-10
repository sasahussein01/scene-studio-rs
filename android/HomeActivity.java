package com.mostafa.scenestudiorust;

import android.app.Activity;
import android.app.NativeActivity;
import android.content.Intent;
import android.content.res.ColorStateList;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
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
public class HomeActivity extends Activity {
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

    /**
     * Dropped in the app's own directory before the editor is started, so the
     * editor opens empty. A file rather than an intent extra because the editor
     * is android.app.NativeActivity: there is no Java activity of ours in the
     * process to read an intent.
     */
    private static final String NEW_PROJECT = "new_project";

    private LinearLayout column;
    private View open;
    private float dp;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        dp = getResources().getDisplayMetrics().density;
        // A marker that is still here was left by a launch that never reached
        // the editor's own startup, so it is stale by definition: the tap it
        // belongs to is long gone, and honouring it would start an empty
        // project on a launch that did not ask for one.
        clearMarker();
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
    protected void onResume() {
        super.onResume();
        // Coming back from the editor: a scene may exist now that did not. A
        // marker still here means the editor finished without ever acting on
        // the tap, so it is cleared before anything else can read it.
        clearMarker();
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

        TextView subtitle = label("Build a room. Light it. Export it.", 15, ON_VARIANT, false);
        add(subtitle, band, ViewGroup.LayoutParams.WRAP_CONTENT, 8);

        View newProject = pill("New Project", true, true);
        newProject.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                openEditor(true);
            }
        });
        add(newProject, band, px(60), shortScreen ? 20 : 32);

        open = pill("Open last scene", false, false);
        open.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                openEditor(false);
            }
        });
        open.setVisibility(hasScene() ? View.VISIBLE : View.GONE);
        add(open, band, px(56), 12);

        TextView foot = label("Scene Studio RS   " + version(), 12, FOOT, false);
        add(foot, band, ViewGroup.LayoutParams.WRAP_CONTENT, shortScreen ? 14 : 36);
        return scroll;
    }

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
     * Starts the editor. New Project leaves a marker behind and takes it away
     * again if the editor will not start, so a launch that fails cannot change
     * what the next launch does. Any other launch clears the marker first: the
     * marker means "the tap that started this launch was New Project", and it
     * must never be read by a launch that was not.
     */
    private void openEditor(boolean newProject) {
        File marker = new File(getFilesDir(), NEW_PROJECT);
        boolean marked = false;
        if (!newProject) {
            clearMarker();
        }
        try {
            if (newProject && !marker.exists()) {
                marked = marker.createNewFile();
            }
            startActivity(new Intent(this, NativeActivity.class));
        } catch (Throwable t) {
            if (marked && !marker.delete()) {
                Log.e(TAG, "could not clear the new project marker");
            }
            Log.e(TAG, "the editor would not start", t);
        }
    }

    /** Takes the new project marker away, whoever left it. */
    private void clearMarker() {
        File marker = new File(getFilesDir(), NEW_PROJECT);
        if (marker.exists() && !marker.delete()) {
            Log.e(TAG, "could not clear the new project marker");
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
