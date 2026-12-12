package com.mostafa.scenestudiorust;

import android.app.Activity;
import android.content.res.ColorStateList;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Rect;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Bundle;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.HorizontalScrollView;
import android.widget.ImageButton;
import android.widget.LinearLayout;
import android.widget.SeekBar;
import android.widget.Switch;
import android.widget.TextView;

import java.io.File;
import java.io.FileOutputStream;

/**
 * The editor, landscape, in panels.
 *
 * A top bar with the project and the document actions, a tool rail down the
 * left, a properties panel down the right, a timeline along the bottom, and
 * the scene's viewport in everything that is left. Every panel is a real view
 * with a 1dp divider, and the viewport is the real renderer: the scene, the
 * grid floor and the objects, lit by the sun.
 */
public class DesignActivity extends Activity
        implements View.OnClickListener, SceneView.FrameSink, Runnable {

    private static final int SURFACE = 0xFF171A21;
    private static final int PANEL = 0xFF141821;
    private static final int LINE = 0xFF272B36;
    private static final int INK = 0xFFF2F4F8;
    private static final int INK_DIM = 0xFF9AA3B2;
    private static final int ACCENT = 0xFFE8A33D;
    private static final int KEY_BG = 0xFF23262F;

    private static final String TAG_ADD = "add";
    private static final String TAG_COLOR = "color";
    private static final String TAG_DELETE = "delete";
    private static final String TAG_UNDO = "undo";
    private static final String TAG_REDO = "redo";
    private static final String TAG_OVERFLOW = "overflow";

    private Scene scene;
    private SceneView view;
    private View root;
    private TextView sizeLabel;
    private ImageButton addKey;
    private ImageButton overflowKey;

    private String shotName = "main";
    private boolean wantShot = true;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        setTheme(android.R.style.Theme_Material_NoActionBar);
        getWindow().setStatusBarColor(Color.TRANSPARENT);
        getWindow().setNavigationBarColor(Color.TRANSPARENT);

        scene = new Scene();
        scene.addDefaultRoom();
        // A short, wide viewport: the camera sits close or the room is a speck.
        scene.camDist = 3.2f;
        scene.camPitch = 0.34f;

        view = new SceneView(this, scene);

        int top = inset(1);
        int bottom = inset(3);
        int left = inset(0);
        int right = inset(2);

        LinearLayout column = new LinearLayout(this);
        column.setOrientation(LinearLayout.VERTICAL);
        column.setBackgroundColor(SURFACE);
        column.setPadding(left, top, right, bottom);

        column.addView(topBar(), new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(48)));
        column.addView(divider(), bar());
        // weightHeight, not weight: inside a column, a weight on the width is
        // a zero-width row and nothing in it draws.
        column.addView(middle(), weightHeight(1f));
        column.addView(divider(), bar());
        column.addView(timeline(), new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(72)));

        root = column;
        setContentView(column);

        SceneLog.line("studio: built landscape " + scene.objects.size() + " objects, insets "
                + left + "," + top + "," + right + "," + bottom);

        if (property("debug.scenestudio.dumpframe") != null) {
            view.setFrameSink(this);
        }
        column.post(this);
    }

    // ---- the panels -------------------------------------------------------

    private View topBar() {
        LinearLayout bar = new LinearLayout(this);
        bar.setOrientation(LinearLayout.HORIZONTAL);
        bar.setGravity(Gravity.CENTER_VERTICAL);
        bar.setBackgroundColor(SURFACE);
        bar.setPadding(dp(14), 0, dp(8), 0);

        TextView name = new TextView(this);
        name.setText("Untitled scene");
        name.setTextColor(INK);
        name.setTextSize(TypedValue.COMPLEX_UNIT_SP, 16);
        name.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        bar.addView(name, weight(1f));

        bar.addView(squareKey(android.R.drawable.ic_menu_revert, TAG_UNDO), keyCell(dp(38)));
        bar.addView(squareKey(android.R.drawable.ic_menu_rotate, TAG_REDO), keyCell(dp(38)));
        overflowKey = squareKey(android.R.drawable.ic_menu_more, TAG_OVERFLOW);
        bar.addView(overflowKey, keyCell(dp(38)));
        return bar;
    }

    /** Rail, viewport, properties: the row between the two bars. */
    private View middle() {
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);

        LinearLayout rail = new LinearLayout(this);
        rail.setOrientation(LinearLayout.VERTICAL);
        rail.setBackgroundColor(SURFACE);
        rail.setPadding(dp(6), dp(8), dp(6), dp(8));
        rail.addView(toolKey(android.R.drawable.ic_menu_view, true, "select"), keyCell(dp(40)));
        addKey = toolKey(android.R.drawable.ic_menu_add, false, TAG_ADD);
        rail.addView(addKey, keyCell(dp(40)));
        rail.addView(toolKey(android.R.drawable.ic_menu_edit, false, TAG_COLOR), keyCell(dp(40)));
        rail.addView(toolKey(android.R.drawable.ic_menu_delete, false, TAG_DELETE), keyCell(dp(40)));
        row.addView(rail, new LinearLayout.LayoutParams(dp(52),
                ViewGroup.LayoutParams.MATCH_PARENT));
        row.addView(dividerVertical(), new LinearLayout.LayoutParams(dp(1),
                ViewGroup.LayoutParams.MATCH_PARENT));

        row.addView(viewport(), weight(1f));
        row.addView(dividerVertical(), new LinearLayout.LayoutParams(dp(1),
                ViewGroup.LayoutParams.MATCH_PARENT));
        row.addView(properties(), new LinearLayout.LayoutParams(dp(206),
                ViewGroup.LayoutParams.MATCH_PARENT));
        return row;
    }

    /** The scene, in a 1dp frame, with the size it is being drawn at. */
    private View viewport() {
        FrameLayout holder = new FrameLayout(this);
        holder.setPadding(dp(6), dp(6), dp(6), dp(6));

        FrameLayout box = new FrameLayout(this);
        GradientDrawable border = new GradientDrawable();
        border.setColor(PANEL);
        border.setStroke(dp(1), LINE);
        box.setBackground(border);
        holder.addView(box, match());

        FrameLayout inner = new FrameLayout(this);
        inner.setPadding(dp(1), dp(1), dp(1), dp(1));
        box.addView(inner, match());
        inner.addView(view, match());

        sizeLabel = new TextView(this);
        sizeLabel.setText("viewport");
        sizeLabel.setTextColor(INK_DIM);
        sizeLabel.setTextSize(TypedValue.COMPLEX_UNIT_SP, 10);
        sizeLabel.setPadding(dp(6), dp(3), dp(6), dp(3));
        GradientDrawable chip = new GradientDrawable();
        chip.setColor(0xCC0E1014);
        chip.setCornerRadius(dp(4));
        sizeLabel.setBackground(chip);
        FrameLayout.LayoutParams lp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.gravity = Gravity.BOTTOM | Gravity.END;
        lp.setMargins(0, 0, dp(8), dp(8));
        box.addView(sizeLabel, lp);
        return holder;
    }

    private View properties() {
        LinearLayout panel = new LinearLayout(this);
        panel.setOrientation(LinearLayout.VERTICAL);
        panel.setBackgroundColor(SURFACE);
        panel.setPadding(dp(14), dp(10), dp(14), dp(10));

        panel.addView(sectionLabel("LIGHT"));
        SeekBar sun = new SeekBar(this);
        sun.setMax(100);
        sun.setProgress(62);
        sun.setProgressTintList(ColorStateList.valueOf(ACCENT));
        sun.setThumbTintList(ColorStateList.valueOf(ACCENT));
        LinearLayout.LayoutParams sp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(36));
        sp.topMargin = dp(2);
        panel.addView(sun, sp);

        panel.addView(divider(), spaced(8));

        LinearLayout gridRow = new LinearLayout(this);
        gridRow.setOrientation(LinearLayout.HORIZONTAL);
        gridRow.setGravity(Gravity.CENTER_VERTICAL);
        gridRow.addView(label("Floor grid", INK, 14, false), weight(1f));
        Switch grid = new Switch(this);
        grid.setChecked(true);
        grid.setThumbTintList(ColorStateList.valueOf(ACCENT));
        grid.setTrackTintList(ColorStateList.valueOf(0x33E8A33D));
        gridRow.addView(grid, new LinearLayout.LayoutParams(dp(52), dp(26)));
        panel.addView(gridRow, spaced(8));

        panel.addView(divider(), spaced(8));

        panel.addView(sectionLabel("OBJECT COLOUR"));
        LinearLayout swatches = new LinearLayout(this);
        swatches.setOrientation(LinearLayout.HORIZONTAL);
        int[] colours = {0xFF6B5340, 0xFF9E4C48, 0xFF4C6B94, 0xFF6B845C, 0xFFB39452};
        for (int i = 0; i < colours.length; i++) {
            View swatch = swatch(colours[i], i == 0);
            LinearLayout.LayoutParams slp = new LinearLayout.LayoutParams(dp(28), dp(28));
            slp.rightMargin = dp(8);
            slp.topMargin = dp(6);
            swatches.addView(swatch, slp);
        }
        panel.addView(swatches);

        panel.addView(divider(), spaced(10));
        panel.addView(label("Sun 62%  ·  1 object selected", INK_DIM, 12, false));
        return panel;
    }

    private View timeline() {
        FrameLayout strip = new FrameLayout(this);
        strip.setBackgroundColor(SURFACE);

        HorizontalScrollView scroll = new HorizontalScrollView(this);
        scroll.setHorizontalScrollBarEnabled(false);
        LinearLayout track = new LinearLayout(this);
        track.setOrientation(LinearLayout.HORIZONTAL);
        track.setGravity(Gravity.CENTER_VERTICAL);
        track.setPadding(dp(10), 0, dp(10), 0);

        for (int i = 0; i < 14; i++) {
            View marker = shotMarker(i == 2);
            LinearLayout.LayoutParams mp = new LinearLayout.LayoutParams(dp(30), dp(30));
            mp.rightMargin = dp(10);
            track.addView(marker, mp);
        }
        // The playhead: a line through the track, where the shot sits.
        View playhead = new View(this);
        playhead.setBackgroundColor(ACCENT);
        LinearLayout.LayoutParams php = new LinearLayout.LayoutParams(dp(2), dp(46));
        php.leftMargin = dp(4);
        track.addView(playhead, php);

        scroll.addView(track);
        strip.addView(scroll, match());
        return strip;
    }

    // ---- the keys ---------------------------------------------------------

    private ImageButton squareKey(int icon, String tag) {
        ImageButton b = new ImageButton(this);
        b.setImageResource(icon);
        b.setColorFilter(INK);
        b.setScaleType(android.widget.ImageView.ScaleType.CENTER_INSIDE);
        b.setPadding(dp(8), dp(8), dp(8), dp(8));
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(KEY_BG);
        shape.setCornerRadius(dp(6));
        b.setBackground(shape);
        b.setTag(tag);
        b.setOnClickListener(this);
        b.setContentDescription(tag);
        return b;
    }

    /** A rail tool: a square key, the active one filled with the accent. */
    private ImageButton toolKey(int icon, boolean active, String tag) {
        ImageButton b = new ImageButton(this);
        b.setImageResource(icon);
        b.setColorFilter(active ? 0xFF201603 : INK);
        b.setScaleType(android.widget.ImageView.ScaleType.CENTER_INSIDE);
        b.setPadding(dp(9), dp(9), dp(9), dp(9));
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(active ? ACCENT : KEY_BG);
        shape.setCornerRadius(dp(6));
        b.setBackground(shape);
        b.setTag(tag);
        b.setOnClickListener(this);
        b.setContentDescription(tag);
        return b;
    }

    private View swatch(int colour, boolean chosen) {
        View v = new View(this);
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(colour);
        shape.setCornerRadius(dp(5));
        shape.setStroke(dp(2), chosen ? ACCENT : LINE);
        v.setBackground(shape);
        return v;
    }

    private View shotMarker(boolean current) {
        View v = new View(this);
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(current ? ACCENT : KEY_BG);
        shape.setCornerRadius(dp(4));
        shape.setStroke(dp(1), current ? ACCENT : LINE);
        v.setBackground(shape);
        return v;
    }

    // ---- interaction ------------------------------------------------------

    @Override
    public void onClick(View v) {
        Object tag = v.getTag();
        String what = tag == null ? "" : tag.toString();
        SceneLog.line("studio: key " + what);
        if (TAG_ADD.equals(what)) {
            scene.apply(Scene.ACTION_ADD);
        } else if (TAG_COLOR.equals(what)) {
            scene.apply(Scene.ACTION_COLOR);
        } else if (TAG_DELETE.equals(what)) {
            scene.apply(Scene.ACTION_DELETE);
        }
        shotName = "after";
        wantShot = true;
        view.requestRender();
    }

    /** Names the viewport with the size it is actually drawn at. */
    public void run() {
        if (sizeLabel != null && view.getWidth() > 0) {
            sizeLabel.setText(view.getWidth() + " x " + view.getHeight());
            SceneLog.line("studio: viewport " + view.getWidth() + "x" + view.getHeight()
                    + " window " + root.getWidth() + "x" + root.getHeight()
                    + " density " + getResources().getDisplayMetrics().density);
            int[] at = new int[2];
            if (addKey != null) {
                addKey.getLocationOnScreen(at);
                SceneLog.line("studio: add key at " + at[0] + "," + at[1] + " "
                        + addKey.getWidth() + "x" + addKey.getHeight());
            }
            if (overflowKey != null) {
                overflowKey.getLocationOnScreen(at);
                SceneLog.line("studio: overflow key at " + at[0] + "," + at[1] + " "
                        + overflowKey.getWidth() + "x" + overflowKey.getHeight());
            }
        }
    }

    // ---- the frame the app writes itself ----------------------------------

    /**
     * The viewport's own pixels from the renderer, with the panels on top.
     *
     * The emulator's screencap is black at this display size, so the app
     * writes its own frame: the GL read-back placed where the viewport sits,
     * then the real views drawn over it. Nothing here is a mock-up.
     */
    @Override
    public void onFrame(Bitmap gl) {
        if (!wantShot || gl == null || root == null || root.getWidth() == 0) {
            return;
        }
        wantShot = false;
        try {
            Bitmap out = Bitmap.createBitmap(root.getWidth(), root.getHeight(),
                    Bitmap.Config.ARGB_8888);
            Canvas canvas = new Canvas(out);
            canvas.drawColor(SURFACE);
            int[] loc = new int[2];
            view.getLocationInWindow(loc);
            Rect where = new Rect(loc[0], loc[1], loc[0] + view.getWidth(),
                    loc[1] + view.getHeight());
            canvas.drawBitmap(gl, null, where, null);
            root.draw(canvas);
            File file = new File(getFilesDir(), "frame-" + shotName + ".png");
            FileOutputStream fos = new FileOutputStream(file);
            out.compress(Bitmap.CompressFormat.PNG, 100, fos);
            fos.close();
            SceneLog.line("studio: frame " + shotName + " " + out.getWidth() + "x"
                    + out.getHeight() + " " + file.length() + " bytes");
        } catch (Throwable t) {
            SceneLog.line("studio: frame failed " + t);
        }
    }

    // ---- small pieces -----------------------------------------------------

    private TextView sectionLabel(String text) {
        TextView t = new TextView(this);
        t.setText(text);
        t.setTextColor(INK_DIM);
        t.setTextSize(TypedValue.COMPLEX_UNIT_SP, 11);
        t.setLetterSpacing(0.12f);
        return t;
    }

    private TextView label(String text, int colour, int sp, boolean medium) {
        TextView t = new TextView(this);
        t.setText(text);
        t.setTextColor(colour);
        t.setTextSize(TypedValue.COMPLEX_UNIT_SP, sp);
        if (medium) {
            t.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        }
        return t;
    }

    private View divider() {
        View v = new View(this);
        v.setBackgroundColor(LINE);
        return v;
    }

    private View dividerVertical() {
        View v = new View(this);
        v.setBackgroundColor(LINE);
        return v;
    }

    private static LinearLayout.LayoutParams bar() {
        return new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 1);
    }

    private static LinearLayout.LayoutParams spaced(int top) {
        LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 1);
        p.topMargin = top;
        p.bottomMargin = top;
        return p;
    }

    private LinearLayout.LayoutParams keyCell(int size) {
        LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(size, size);
        p.leftMargin = dp(2);
        p.rightMargin = dp(2);
        p.topMargin = dp(6);
        p.bottomMargin = dp(6);
        return p;
    }

    private static LinearLayout.LayoutParams weight(float w) {
        return new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, w);
    }

    /** Fills the rest of a column: full width, height from the weight. */
    private static LinearLayout.LayoutParams weightHeight(float w) {
        return new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, w);
    }

    private static FrameLayout.LayoutParams match() {
        return new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT);
    }

    /** 0 left, 1 top, 2 right, 3 bottom: the bars a phone has, in pixels. */
    private static int inset(int which) {
        String forced = property("debug.scenestudio.insets");
        if (forced == null) {
            return 0;
        }
        String[] p = forced.split(",");
        if (p.length != 4) {
            return 0;
        }
        try {
            return Integer.parseInt(p[which].trim());
        } catch (Throwable t) {
            return 0;
        }
    }

    private static String property(String name) {
        try {
            Class<?> sp = Class.forName("android.os.SystemProperties");
            java.lang.reflect.Method get = sp.getMethod("get", String.class);
            String v = (String) get.invoke(null, name);
            if (v != null && v.length() > 0) {
                return v;
            }
        } catch (Throwable ignored) {
        }
        return null;
    }

    private int dp(int v) {
        return (int) (v * getResources().getDisplayMetrics().density + 0.5f);
    }
}
