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
public class DesignActivity extends Activity {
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

        root.addView(appBar(), match());
        root.addView(canvas(), weight(1f));
        root.addView(controls(), wrap());
        root.addView(actionBar(), wrap());

        setContentView(root);
        View content = root;
        String forced = forcedInsets();
        if (forced != null) {
            String[] p = forced.split(",");
            if (p.length == 4) {
                content.setPadding(parse(p[0]), parse(p[1]), parse(p[2]), parse(p[3]));
            }
        }
        SceneLog.line("design: screen built");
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

        TextView ratio = new TextView(this);
        ratio.setText("9:16");
        ratio.setTextColor(INK);
        ratio.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        GradientDrawable pill = new GradientDrawable();
        pill.setColor(0xFF23262F);
        pill.setCornerRadius(dp(14));
        ratio.setBackground(pill);
        ratio.setPadding(dp(12), dp(6), dp(12), dp(6));
        FrameLayout.LayoutParams rp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        rp.gravity = Gravity.BOTTOM | Gravity.END;
        rp.setMargins(0, 0, dp(14), dp(14));
        frame.addView(ratio, rp);
        return holder;
    }

    private View controls() {
        LinearLayout column = new LinearLayout(this);
        column.setOrientation(LinearLayout.VERTICAL);
        column.setPadding(dp(20), dp(4), dp(20), dp(4));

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
        LinearLayout.LayoutParams sp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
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
        grid.setThumbTintList(ColorStateList.valueOf(ACCENT));
        row.addView(grid, wrap());
        column.addView(row, wrap());
        return column;
    }

    private View actionBar() {
        LinearLayout bar = new LinearLayout(this);
        bar.setOrientation(LinearLayout.HORIZONTAL);
        bar.setBackgroundColor(SURFACE);
        bar.setPadding(dp(10), dp(10), dp(10), dp(10));
        bar.addView(key("Add", false), weight(1f));
        bar.addView(key("Colour", false), weight(1f));
        bar.addView(key("Delete", false), weight(1f));
        bar.addView(key("Export", true), weight(1f));
        return bar;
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
        LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(0, dp(52), 1f);
        p.setMargins(dp(4), 0, dp(4), 0);
        b.setLayoutParams(p);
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

    private static LinearLayout.LayoutParams weight(float w) {
        return new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, w);
    }
}
