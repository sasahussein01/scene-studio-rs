package com.mostafa.scenestudiorust;

import android.app.Activity;
import android.content.res.ColorStateList;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Bundle;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.SeekBar;
import android.widget.Switch;
import android.widget.TextView;

/**
 * The design proposal: one screen, no renderer, no scene, nothing drawn by hand.
 *
 * Every element is a platform view on a Material theme, so the shapes, the
 * states, the text metrics and the spacing are Android's rather than ours. The
 * only custom drawing is the preview's rounded background, which is a
 * GradientDrawable - a shape, not a rectangle we painted.
 */
public class DesignActivity extends Activity implements Runnable {
    private View root;
    private static final int BG = 0xFF0E1014;
    private static final int SURFACE = 0xFF171A21;
    private static final int INK = 0xFFF2F4F8;
    private static final int INK_DIM = 0xFF9AA3B2;
    private static final int ACCENT = 0xFFE8A33D;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        setTheme(android.R.style.Theme_Material_NoActionBar);
        getWindow().setStatusBarColor(SURFACE);
        getWindow().setNavigationBarColor(SURFACE);

        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(BG);

        // wrap, not match: a match-parent height in a vertical LinearLayout
        // takes the whole window and pushes every other band off the screen.
        root.addView(appBar(), wrap());
        // weightHeight, not weight: weight() is width 0 with a weight, which
        // is right inside a row and zero wide inside this column.
        root.addView(canvas(), weightHeight(1f));
        root.addView(controls(), wrap());
        root.addView(actionBar(), wrap());

        setContentView(root);
        this.root = root;
        View content = root;
        String forced = forcedInsets();
        if (forced != null) {
            String[] p = forced.split(",");
            if (p.length == 4) {
                content.setPadding(parse(p[0]), parse(p[1]), parse(p[2]), parse(p[3]));
            }
        }
        SceneLog.line("design: screen built");
        if (property("debug.scenestudio.dumpframe") != null) {
            content.post(this);
        }
    }

    /**
     * Writes the window to a PNG in the app's files directory.
     *
     * The emulator's own screencap came back empty, and a screen that cannot
     * be photographed cannot be checked. This draws the real hierarchy - the
     * same views, the same theme, the same padding - at the display's own
     * pixel size, so the picture is the app's pixels and not a mock-up of
     * them. It runs only when the property above is set.
     */
    public void run() {
        if (root == null) {
            return;
        }
        try {
            int w = getResources().getDisplayMetrics().widthPixels;
            int h = getResources().getDisplayMetrics().heightPixels;
            root.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY));
            root.layout(0, 0, w, h);
            android.graphics.Bitmap bmp = android.graphics.Bitmap.createBitmap(
                    w, h, android.graphics.Bitmap.Config.ARGB_8888);
            StringBuilder bands = new StringBuilder();
            ViewGroup stack = (ViewGroup) root;
            for (int i = 0; i < stack.getChildCount(); i++) {
                View child = stack.getChildAt(i);
                bands.append(" ").append(i).append(":").append(child.getTop())
                        .append("..").append(child.getBottom());
            }
            SceneLog.line("design: bands " + bands.toString().trim());
            View controls = stack.getChildAt(2);
            if (controls instanceof ViewGroup) {
                ViewGroup column = (ViewGroup) controls;
                StringBuilder inner = new StringBuilder();
                for (int i = 0; i < column.getChildCount(); i++) {
                    View child = column.getChildAt(i);
                    inner.append(" ").append(i).append(":").append(child.getTop())
                            .append("..").append(child.getBottom())
                            .append(" w").append(child.getWidth());
                }
                SceneLog.line("design: controls " + inner.toString().trim());
                if (column.getChildCount() > 2 && column.getChildAt(2) instanceof ViewGroup) {
                    ViewGroup row = (ViewGroup) column.getChildAt(2);
                    if (row.getChildCount() > 1 && row.getChildAt(1) instanceof Switch) {
                        Switch sw = (Switch) row.getChildAt(1);
                        android.graphics.drawable.Drawable thumb = sw.getThumbDrawable();
                        android.graphics.drawable.Drawable track = sw.getTrackDrawable();
                        SceneLog.line("design: switch view " + sw.getWidth() + "x" + sw.getHeight()
                                + " thumb " + (thumb == null ? "none"
                                        : thumb.getIntrinsicWidth() + "x" + thumb.getIntrinsicHeight())
                                + " track " + (track == null ? "none"
                                        : track.getIntrinsicWidth() + "x" + track.getIntrinsicHeight()));
                    }
                }
            }
            root.draw(new android.graphics.Canvas(bmp));
            java.io.File out = new java.io.File(getFilesDir(), "frame.png");
            java.io.FileOutputStream fos = new java.io.FileOutputStream(out);
            bmp.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, fos);
            fos.close();
            SceneLog.line("design: frame written " + w + "x" + h + " " + out.getAbsolutePath()
                    + " " + out.length() + " bytes");
        } catch (Throwable t) {
            SceneLog.line("design: frame dump failed: " + t);
        }
    }

    private View appBar() {
        LinearLayout bar = new LinearLayout(this);
        bar.setOrientation(LinearLayout.HORIZONTAL);
        bar.setGravity(Gravity.CENTER_VERTICAL);
        bar.setBackgroundColor(SURFACE);
        bar.setPadding(dp(20), dp(14), dp(8), dp(14));

        TextView title = new TextView(this);
        title.setText("Scene Studio");
        title.setTextColor(INK);
        title.setTextSize(TypedValue.COMPLEX_UNIT_SP, 20);
        title.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        bar.addView(title, weight(1f));

        TextView overflow = new TextView(this);
        overflow.setText("\u22EE");
        overflow.setTextColor(INK_DIM);
        overflow.setTextSize(TypedValue.COMPLEX_UNIT_SP, 22);
        overflow.setGravity(Gravity.CENTER);
        LinearLayout.LayoutParams op = new LinearLayout.LayoutParams(dp(48), dp(48));
        bar.addView(overflow, op);
        return bar;
    }

    private View canvas() {
        FrameLayout holder = new FrameLayout(this);
        holder.setPadding(dp(16), dp(16), dp(16), dp(12));

        FrameLayout frame = new FrameLayout(this);
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(SURFACE);
        shape.setCornerRadius(dp(20));
        frame.setBackground(shape);
        holder.addView(frame, match());

        TextView label = new TextView(this);
        label.setText("PREVIEW");
        label.setTextColor(INK_DIM);
        label.setLetterSpacing(0.18f);
        label.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        label.setGravity(Gravity.CENTER);
        frame.addView(label, match());

        return holder;
    }

    private View controls() {
        LinearLayout column = new LinearLayout(this);
        column.setOrientation(LinearLayout.VERTICAL);
        column.setPadding(dp(20), dp(6), dp(20), dp(10));

        TextView heading = new TextView(this);
        heading.setText("Light");
        heading.setTextColor(INK);
        heading.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15);
        heading.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        column.addView(heading, wrap());

        SeekBar sun = new SeekBar(this);
        sun.setMax(100);
        sun.setProgress(62);
        sun.setProgressTintList(ColorStateList.valueOf(ACCENT));
        sun.setThumbTintList(ColorStateList.valueOf(ACCENT));
        // A seek bar asked for wrap-content height reserves room for a thumb
        // far bigger than its own: 40dp holds the thumb and the track.
        LinearLayout.LayoutParams sp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(40));
        sp.topMargin = dp(4);
        column.addView(sun, sp);

        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.CENTER_VERTICAL);
        TextView gridLabel = new TextView(this);
        gridLabel.setText("Floor grid");
        gridLabel.setTextColor(INK_DIM);
        gridLabel.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15);
        row.addView(gridLabel, weight(1f));
        Switch grid = new Switch(this);
        grid.setChecked(true);
        // The thumb is the accent; the track is the accent at a fifth of its
        // strength, so the switch reads as on without a second full colour.
        grid.setThumbTintList(ColorStateList.valueOf(ACCENT));
        grid.setTrackTintList(ColorStateList.valueOf(0x33E8A33D));
        // wrap() is match-parent width, which in a row took the whole row and
        // left the label zero wide.
        // The platform switch stretches its thumb to the height it is given,
        // so a 32dp-tall view drew a 26dp thumb on a 14dp track. 26dp puts the
        // thumb back at the 20dp the widget draws it at.
        row.addView(grid, new LinearLayout.LayoutParams(dp(52), dp(26)));
        LinearLayout.LayoutParams rlp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        rlp.topMargin = dp(6);
        column.addView(row, rlp);
        return column;
    }

    private View actionBar() {
        LinearLayout bar = new LinearLayout(this);
        bar.setOrientation(LinearLayout.HORIZONTAL);
        bar.setBackgroundColor(SURFACE);
        bar.setPadding(dp(10), dp(10), dp(10), dp(10));
        bar.addView(key("Add", false), keyParams());
        bar.addView(key("Colour", false), keyParams());
        bar.addView(key("Delete", false), keyParams());
        bar.addView(key("Export", true), keyParams());
        return bar;
    }

    /** A key is 52dp tall whatever its label needs, so the bar is one height. */
    private LinearLayout.LayoutParams keyParams() {
        LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(0, dp(52), 1f);
        p.setMargins(dp(4), 0, dp(4), 0);
        return p;
    }

    private Button key(String label, boolean accent) {
        Button b = new Button(this);
        b.setText(label);
        b.setAllCaps(false);
        b.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15);
        if (accent) {
            b.setBackgroundTintList(ColorStateList.valueOf(ACCENT));
            b.setTextColor(0xFF201603);
        } else {
            b.setBackgroundTintList(ColorStateList.valueOf(0xFF23262F));
            b.setTextColor(INK);
        }
        b.setLayoutParams(keyParams());
        return b;
    }

    private static int parse(String s) {
        try {
            return Integer.parseInt(s.trim());
        } catch (Throwable t) {
            return 0;
        }
    }

    private static String forcedInsets() {
        return property("debug.scenestudio.insets");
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

    private static LinearLayout.LayoutParams match() {
        return new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT);
    }

    private static LinearLayout.LayoutParams wrap() {
        return new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
    }

    /** Fills the rest of a column: full width, height from the weight. */
    private static LinearLayout.LayoutParams weightHeight(float w) {
        return new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, w);
    }

    private static LinearLayout.LayoutParams weight(float w) {
        return new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, w);
    }
}
