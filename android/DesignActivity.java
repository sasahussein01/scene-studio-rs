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
 * The editor, landscape, in cards.
 *
 * A warm off-white page with white cards floating on it: the document bar at
 * the top, the tools down the left, the properties on the right, the timeline
 * along the foot, and the scene in the middle. Nothing is separated by a line;
 * space and the card edges do that work.
 *
 * The viewport is the real renderer - Scene holds the room, SceneView draws it
 * with the sun - so this screen is exactly as good as the scene is.
 */
public class DesignActivity extends Activity
        implements View.OnClickListener, SceneView.FrameSink, Runnable {

    /** Warm off-white page, white cards, dark grey text, one warm accent. */
    private static final int PAGE = 0xFFF7F4EF;
    private static final int CARD = 0xFFFFFFFF;
    private static final int INK = 0xFF2E2C2A;
    private static final int INK_DIM = 0xFF8C8781;
    private static final int ACCENT = 0xFFD9803A;
    private static final int CHIP = 0xE6FFFFFF;
    private static final int WELL = 0xFFF1EDE7;

    private static final String TAG_ADD = "add";
    private static final String TAG_COLOR = "color";
    private static final String TAG_DELETE = "delete";
    private static final String TAG_UNDO = "undo";
    private static final String TAG_REDO = "redo";
    private static final String TAG_OVERFLOW = "overflow";
    private static final String TAG_COLLAPSE = "collapse";
    private static final String TAG_TEX = "texture";

    private Scene scene;
    private SceneView view;
    /** When set, the viewport is drawn by Filament instead of our own GLES code. */
    private static final boolean FILAMENT = true;
    private FilamentView fview;
    private View viewportView;
    private View root;
    private View viewportCard;
    private TextView sizeLabel;
    private ImageButton addKey;
    private ImageButton overflowKey;
    private LinearLayout propsCard;
    private LinearLayout propsBody;
    private TextView collapseKey;
    private boolean propsFolded;
    private boolean texLoading;
    private boolean modelLoading;

    private String shotName = "main";
    private boolean wantShot = true;
    private boolean shotDue;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        setTheme(android.R.style.Theme_Material_Light_NoActionBar);
        getWindow().setStatusBarColor(PAGE);
        getWindow().setNavigationBarColor(PAGE);

        scene = new Scene();
        scene.addDefaultRoom();
        // A short, wide viewport: the camera looks down on the room from
        // close, or the room is a speck in a letterbox.
        // Orbited to the far side of the room: from the near side the lamp
        // stands between the eye and the table and fills a third of the frame.
        // Only the angle is chosen here. The distance and the point the camera
        // looks at are measured from the scene and the viewport's shape, so a
        // wider viewport frames the room closer instead of leaving it small.
        scene.camYaw = 2.3f;
        scene.camPitch = 0.12f;

        view = new SceneView(this, scene);
        view.setBackgroundColor(PAGE);
        if (FILAMENT) {
            fview = new FilamentView(this);
            fview.setBackgroundColor(PAGE);
            viewportView = fview;
        } else {
            viewportView = view;
        }

        int top = inset(1);
        int bottom = inset(3);
        int left = inset(0);
        int right = inset(2);

        FrameLayout page = new FrameLayout(this);
        page.setBackgroundColor(PAGE);
        // Only the bars get space of their own: every point spent on page
        // margin is a point the viewport does not have.
        page.setPadding(left + dp(8), top, right + dp(8), bottom);

        LinearLayout column = new LinearLayout(this);
        column.setOrientation(LinearLayout.VERTICAL);
        column.addView(documentBar(), new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(36)));
        column.addView(gap(4), new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(4)));
        column.addView(middle(), weightHeight(1f));
        column.addView(gap(4), new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(4)));
        column.addView(timeline(), new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(28)));
        page.addView(column, match());

        root = page;
        setContentView(page);

        SceneLog.line("studio: built landscape " + scene.objects.size() + " objects, insets "
                + left + "," + top + "," + right + "," + bottom);

        // Folded on first run. The viewport is the point of the screen, and a
        // panel that is always open is a panel that always takes from it.
        setPropsFolded(true);

        if (property("debug.scenestudio.dumpframe") != null) {
            view.setFrameSink(this);
        }
        column.post(this);
    }

    // ---- the cards --------------------------------------------------------

    private View documentBar() {
        LinearLayout bar = new LinearLayout(this);
        bar.setOrientation(LinearLayout.HORIZONTAL);
        bar.setGravity(Gravity.CENTER_VERTICAL);
        bar.setBackground(card(dp(14)));
        bar.setElevation(dp(6));
        bar.setPadding(dp(16), 0, dp(10), 0);

        TextView name = new TextView(this);
        name.setText("Untitled scene");
        name.setTextColor(INK);
        name.setTextSize(TypedValue.COMPLEX_UNIT_SP, 17);
        name.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        bar.addView(name, weight(1f));

        bar.addView(circleKey(android.R.drawable.ic_menu_revert, TAG_UNDO), circleCell(dp(28)));
        bar.addView(circleKey(android.R.drawable.ic_menu_rotate, TAG_REDO), circleCell(dp(28)));
        overflowKey = circleKey(android.R.drawable.ic_menu_more, TAG_OVERFLOW);
        bar.addView(overflowKey, circleCell(dp(28)));
        return bar;
    }

    private View middle() {
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);

        LinearLayout rail = new LinearLayout(this);
        rail.setOrientation(LinearLayout.VERTICAL);
        rail.setGravity(Gravity.TOP | Gravity.CENTER_HORIZONTAL);
        rail.setBackground(card(dp(18)));
        rail.setElevation(dp(6));
        rail.setPadding(dp(5), dp(4), dp(5), dp(4));
        rail.addView(toolKey(android.R.drawable.ic_menu_view, true, "select"), circleCell(dp(30)));
        addKey = toolKey(android.R.drawable.ic_menu_add, false, TAG_ADD);
        rail.addView(addKey, circleCell(dp(30)));
        rail.addView(toolKey(android.R.drawable.ic_menu_edit, false, TAG_COLOR), circleCell(dp(30)));
        rail.addView(toolKey(android.R.drawable.ic_menu_delete, false, TAG_DELETE),
                circleCell(dp(30)));
        rail.addView(toolKey(android.R.drawable.ic_menu_gallery, false, TAG_TEX),
                circleCell(dp(30)));
        LinearLayout.LayoutParams railLp = new LinearLayout.LayoutParams(dp(46),
                ViewGroup.LayoutParams.MATCH_PARENT);
        railLp.rightMargin = dp(6);
        row.addView(rail, railLp);

        LinearLayout.LayoutParams vp = new LinearLayout.LayoutParams(0,
                ViewGroup.LayoutParams.MATCH_PARENT, 1f);
        vp.rightMargin = dp(6);
        row.addView(viewport(), vp);
        row.addView(properties(), new LinearLayout.LayoutParams(dp(46),
                ViewGroup.LayoutParams.MATCH_PARENT));
        return row;
    }

    /** The scene in a white card, inset so the card reads as its frame. */
    private View viewport() {
        viewportCard = new FrameLayout(this);
        viewportCard.setBackground(card(dp(18)));
        viewportCard.setElevation(dp(6));
        ((ViewGroup) viewportCard).setPadding(dp(8), dp(8), dp(8), dp(8));
        ((ViewGroup) viewportCard).addView(viewportView, match());

        sizeLabel = new TextView(this);
        sizeLabel.setText("viewport");
        sizeLabel.setTextColor(INK);
        sizeLabel.setTextSize(TypedValue.COMPLEX_UNIT_SP, 10);
        sizeLabel.setPadding(dp(7), dp(3), dp(7), dp(3));
        GradientDrawable chip = new GradientDrawable();
        chip.setColor(CHIP);
        chip.setCornerRadius(dp(6));
        sizeLabel.setBackground(chip);
        FrameLayout.LayoutParams lp = new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.gravity = Gravity.BOTTOM | Gravity.END;
        lp.setMargins(0, 0, dp(16), dp(16));
        ((ViewGroup) viewportCard).addView(sizeLabel, lp);
        return viewportCard;
    }

    private View properties() {
        LinearLayout card = new LinearLayout(this);
        card.setOrientation(LinearLayout.VERTICAL);
        card.setBackground(card(dp(18)));
        card.setElevation(dp(6));
        card.setPadding(dp(12), dp(8), dp(12), dp(10));
        propsCard = card;

        LinearLayout head = new LinearLayout(this);
        head.setOrientation(LinearLayout.HORIZONTAL);
        head.setGravity(Gravity.CENTER_VERTICAL);
        head.addView(sectionLabel("PROPERTIES"), weight(1f));
        collapseKey = new TextView(this);
        collapseKey.setText("\u00BB");
        collapseKey.setTextColor(INK);
        collapseKey.setTextSize(TypedValue.COMPLEX_UNIT_SP, 16);
        collapseKey.setGravity(Gravity.CENTER);
        collapseKey.setBackground(circle(WELL));
        collapseKey.setTag(TAG_COLLAPSE);
        collapseKey.setOnClickListener(this);
        head.addView(collapseKey, new LinearLayout.LayoutParams(dp(24), dp(24)));
        card.addView(head, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));

        LinearLayout body = new LinearLayout(this);
        body.setOrientation(LinearLayout.VERTICAL);
        propsBody = body;
        card.addView(body, topMargin(dp(8)));

        body.addView(sectionLabel("LIGHT"));
        SeekBar sun = new SeekBar(this);
        sun.setMax(100);
        sun.setProgress(62);
        sun.setProgressTintList(ColorStateList.valueOf(ACCENT));
        sun.setThumbTintList(ColorStateList.valueOf(ACCENT));
        LinearLayout.LayoutParams sp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, dp(24));
        sp.topMargin = dp(2);
        body.addView(sun, sp);

        LinearLayout gridRow = new LinearLayout(this);
        gridRow.setOrientation(LinearLayout.HORIZONTAL);
        gridRow.setGravity(Gravity.CENTER_VERTICAL);
        gridRow.addView(label("Floor grid", INK, 13, false), weight(1f));
        Switch grid = new Switch(this);
        grid.setChecked(true);
        grid.setThumbTintList(ColorStateList.valueOf(ACCENT));
        grid.setTrackTintList(ColorStateList.valueOf(0xFFD8D1C6));
        gridRow.addView(grid, new LinearLayout.LayoutParams(dp(52), dp(26)));
        LinearLayout.LayoutParams gp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        gp.topMargin = dp(8);
        body.addView(gridRow, gp);

        body.addView(sectionLabel("OBJECT COLOUR"), topMargin(dp(10)));
        LinearLayout swatches = new LinearLayout(this);
        swatches.setOrientation(LinearLayout.HORIZONTAL);
        int[] colours = {0xFF6B5340, 0xFF9E4C48, 0xFF4C6B94, 0xFF6B845C, 0xFFB39452};
        for (int i = 0; i < colours.length; i++) {
            View swatch = swatch(colours[i], i == 0);
            LinearLayout.LayoutParams slp = new LinearLayout.LayoutParams(dp(22), dp(22));
            slp.rightMargin = dp(6);
            slp.topMargin = dp(6);
            swatches.addView(swatch, slp);
        }
        body.addView(swatches);

        return card;
    }

    private View timeline() {
        LinearLayout card = new LinearLayout(this);
        card.setOrientation(LinearLayout.HORIZONTAL);
        card.setGravity(Gravity.CENTER_VERTICAL);
        card.setBackground(card(dp(18)));
        card.setElevation(dp(6));
        card.setPadding(dp(10), dp(4), dp(10), dp(4));

        HorizontalScrollView scroll = new HorizontalScrollView(this);
        scroll.setHorizontalScrollBarEnabled(false);
        LinearLayout track = new LinearLayout(this);
        track.setOrientation(LinearLayout.HORIZONTAL);
        track.setGravity(Gravity.CENTER_VERTICAL);
        for (int i = 0; i < 16; i++) {
            View marker = shotMarker(i == 2);
            LinearLayout.LayoutParams mp = new LinearLayout.LayoutParams(dp(20), dp(20));
            mp.rightMargin = dp(6);
            track.addView(marker, mp);
        }
        View playhead = new View(this);
        GradientDrawable bar = new GradientDrawable();
        bar.setColor(ACCENT);
        bar.setCornerRadius(dp(1));
        playhead.setBackground(bar);
        LinearLayout.LayoutParams php = new LinearLayout.LayoutParams(dp(2), dp(20));
        php.leftMargin = dp(2);
        track.addView(playhead, php);
        scroll.addView(track);
        card.addView(scroll, new LinearLayout.LayoutParams(0,
                ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        return card;
    }

    // ---- the keys ---------------------------------------------------------

    private ImageButton circleKey(int icon, String tag) {
        ImageButton b = new ImageButton(this);
        b.setImageResource(icon);
        b.setColorFilter(INK);
        b.setScaleType(android.widget.ImageView.ScaleType.CENTER_INSIDE);
        b.setPadding(dp(7), dp(7), dp(7), dp(7));
        b.setBackground(circle(WELL));
        b.setTag(tag);
        b.setOnClickListener(this);
        b.setContentDescription(tag);
        return b;
    }

    /** A rail tool: a circle, the active one filled with the accent. */
    private ImageButton toolKey(int icon, boolean active, String tag) {
        ImageButton b = new ImageButton(this);
        b.setImageResource(icon);
        b.setColorFilter(active ? 0xFFFFFFFF : INK);
        b.setScaleType(android.widget.ImageView.ScaleType.CENTER_INSIDE);
        b.setPadding(dp(8), dp(8), dp(8), dp(8));
        b.setBackground(circle(active ? ACCENT : WELL));
        if (active) {
            b.setElevation(dp(4));
        }
        b.setTag(tag);
        b.setOnClickListener(this);
        b.setContentDescription(tag);
        return b;
    }

    private View swatch(int colour, boolean chosen) {
        View v = new View(this);
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(colour);
        shape.setCornerRadius(dp(6));
        if (chosen) {
            shape.setStroke(dp(2), ACCENT);
        }
        v.setBackground(shape);
        return v;
    }

    private View shotMarker(boolean current) {
        View v = new View(this);
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(current ? ACCENT : WELL);
        shape.setCornerRadius(dp(7));
        v.setBackground(shape);
        return v;
    }

    // ---- interaction ------------------------------------------------------

    @Override
    public void onClick(View v) {
        Object tag = v.getTag();
        String what = tag == null ? "" : tag.toString();
        SceneLog.line("studio: key " + what);
        if (TAG_COLLAPSE.equals(what)) {
            setPropsFolded(!propsFolded);
            SceneLog.line("studio: properties " + (propsFolded ? "folded" : "open"));
            shotName = propsFolded ? "folded" : "open";
            // The shot waits for the layout pass: the last folded frame was
            // taken at the click and showed the old width.
            shotDue = true;
            root.postDelayed(this, 400);
            return;
        }
        if (TAG_TEX.equals(what)) {
            // Fetches a CC0 wood texture from the library and puts it on the
            // floor. The frame is taken when the bytes arrive, not now.
            startTextureLoad();
            return;
        }
        if (TAG_ADD.equals(what)) {
            if (fview != null) {
                startModelLoad();
                return;
            }
            scene.apply(Scene.ACTION_ADD);
        } else if (TAG_COLOR.equals(what)) {
            scene.apply(Scene.ACTION_COLOR);
        } else if (TAG_DELETE.equals(what)) {
            scene.apply(Scene.ACTION_DELETE);
        }
        shotName = "after";
        shotDue = true;
        root.postDelayed(this, 400);
    }

    /** Fetches one furniture model from the library, off the UI thread. */
    private void startModelLoad() {
        if (modelLoading) {
            return;
        }
        modelLoading = true;
        SceneLog.line("studio: model start");
        new Thread(new ModelLoader(this)).start();
    }

    /** The download, on its own thread; nothing here touches a view. */
    private static final class ModelLoader implements Runnable {
        private final DesignActivity act;

        ModelLoader(DesignActivity a) {
            act = a;
        }

        public void run() {
            try {
                String id = AssetStore.pickModel(act, "furniture");
                SceneLog.line("studio: model id " + id);
                AssetStore.Bundle b = AssetStore.fetchModel(act, id);
                SceneLog.line("studio: model gltf " + b.gltf.length + " bytes "
                        + b.uris.length + " files");
                act.fview.setModel(b.gltf, b.uris, b.data);
                try {
                    act.fview.setEnvironment(AssetStore.fetchHdri(act));
                } catch (Exception e) {
                    SceneLog.line("studio: hdri failed " + e);
                }
                act.runOnUiThread(new ModelArrived(act));
            } catch (Exception e) {
                SceneLog.line("studio: model failed " + e);
                act.runOnUiThread(new ModelArrived(act));
            }
        }
    }

    /** Back on the UI thread: give the model a moment, then take the frame. */
    private static final class ModelArrived implements Runnable {
        private final DesignActivity act;

        ModelArrived(DesignActivity a) {
            act = a;
        }

        public void run() {
            act.modelLoading = false;
            act.shotName = "after";
            act.shotDue = true;
            act.root.postDelayed(act, 1500);
        }
    }

    /** Fetches one texture from the library, off the UI thread. */
    private void startTextureLoad() {
        if (texLoading) {
            return;
        }
        texLoading = true;
        SceneLog.line("studio: texture start");
        new Thread(new TextureLoader(this)).start();
    }

    /** The download, on its own thread; nothing here touches a view. */
    private static final class TextureLoader implements Runnable {
        private final DesignActivity act;

        TextureLoader(DesignActivity a) {
            act = a;
        }

        public void run() {
            try {
                String id = AssetStore.pickWoodTexture(act);
                SceneLog.line("studio: texture id " + id);
                String url = AssetStore.diffuseUrl(act, id);
                SceneLog.line("studio: texture url " + url);
                byte[] jpg = AssetStore.get(act, url);
                SceneLog.line("studio: texture bytes " + jpg.length);
                act.view.setFloorTexture(jpg);
                act.runOnUiThread(new TextureArrived(act));
            } catch (Exception e) {
                SceneLog.line("studio: texture failed " + e);
                act.runOnUiThread(new TextureArrived(act));
            }
        }
    }

    /** Back on the UI thread: take the frame that shows the new texture. */
    private static final class TextureArrived implements Runnable {
        private final DesignActivity act;

        TextureArrived(DesignActivity a) {
            act = a;
        }

        public void run() {
            act.texLoading = false;
            act.shotName = "tex";
            act.shotDue = true;
            act.root.postDelayed(act, 900);
        }
    }

    /** Folds the properties card to a strip, or opens it again. */
    private void setPropsFolded(boolean folded) {
        propsFolded = folded;
        if (propsCard == null) {
            return;
        }
        ViewGroup.LayoutParams lp = propsCard.getLayoutParams();
        lp.width = dp(folded ? 46 : 190);
        propsCard.setLayoutParams(lp);
        propsBody.setVisibility(folded ? View.GONE : View.VISIBLE);
        if (collapseKey != null) {
            collapseKey.setText(folded ? "\u00AB" : "\u00BB");
        }
    }

    /** Names the viewport with its size, and takes a shot once layout is done. */
    public void run() {
        if (shotDue) {
            shotDue = false;
            if (fview != null) {
                fview.capture(shotName);
            } else {
                wantShot = true;
                view.requestRender();
            }
        }
        if (sizeLabel == null || viewportView.getWidth() <= 0) {
            return;
        }
        sizeLabel.setText(viewportView.getWidth() + " x " + viewportView.getHeight());
        SceneLog.line("studio: viewport " + viewportView.getWidth() + "x"
                + viewportView.getHeight()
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

    // ---- the frame the app writes itself ----------------------------------

    /**
     * The viewport's own pixels from the renderer, with the cards on top.
     *
     * The emulator's screencap is black at this display size, so the app
     * writes its own frame: the page, the cards, then the scene placed where
     * the viewport sits, then the one caption that lives over the scene. Both
     * layers are the app's real pixels.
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
            root.draw(canvas);
            int[] loc = new int[2];
            view.getLocationInWindow(loc);
            Rect where = new Rect(loc[0], loc[1], loc[0] + view.getWidth(),
                    loc[1] + view.getHeight());
            canvas.drawBitmap(gl, null, where, null);
            // The caption sits over the scene, so it goes on after it.
            int[] chip = new int[2];
            sizeLabel.getLocationInWindow(chip);
            canvas.save();
            canvas.translate(chip[0], chip[1]);
            sizeLabel.draw(canvas);
            canvas.restore();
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

    private GradientDrawable card(int radius) {
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(CARD);
        shape.setCornerRadius(radius);
        return shape;
    }

    private GradientDrawable circle(int colour) {
        GradientDrawable shape = new GradientDrawable();
        shape.setShape(GradientDrawable.OVAL);
        shape.setColor(colour);
        return shape;
    }

    private View gap(int size) {
        return new View(this);
    }

    private TextView sectionLabel(String text) {
        TextView t = new TextView(this);
        t.setText(text);
        t.setTextColor(INK_DIM);
        t.setTextSize(TypedValue.COMPLEX_UNIT_SP, 10);
        t.setLetterSpacing(0.14f);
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

    private LinearLayout.LayoutParams circleCell(int size) {
        LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(size, size);
        p.topMargin = dp(2);
        p.bottomMargin = dp(2);
        return p;
    }

    private static LinearLayout.LayoutParams topMargin(int v) {
        LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        p.topMargin = v;
        return p;
    }

    private static LinearLayout.LayoutParams weight(float w) {
        return new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, w);
    }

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
