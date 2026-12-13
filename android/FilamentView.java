package com.mostafa.scenestudiorust;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.os.Handler;
import android.os.Looper;
import android.view.PixelCopy;
import android.view.SurfaceHolder;
import android.view.SurfaceView;

import com.google.android.filament.Camera;
import com.google.android.filament.Engine;
import com.google.android.filament.EntityManager;
import com.google.android.filament.IndirectLight;
import com.google.android.filament.LightManager;
import com.google.android.filament.Renderer;
import com.google.android.filament.Scene;
import com.google.android.filament.Skybox;
import com.google.android.filament.SwapChain;
import com.google.android.filament.Texture;
import com.google.android.filament.View;
import com.google.android.filament.Viewport;
import com.google.android.filament.gltfio.AssetLoader;
import com.google.android.filament.gltfio.FilamentAsset;
import com.google.android.filament.gltfio.ResourceLoader;
import com.google.android.filament.gltfio.UbershaderProvider;
import com.google.android.filament.utils.IBLPrefilterContext;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.FloatBuffer;

/**
 * The viewport, drawn by Filament instead of our own GLES code.
 *
 * Filament owns the surface and the swap chain, so the frame dump no longer
 * comes from reading our own GL buffer: it comes from PixelCopy, which is the
 * only honest way to get a picture of a surface we do not render ourselves.
 *
 * The room is lit by one sun with real shadows plus a small ambient term from
 * a spherical harmonic. That ambient is what keeps the shadowed side from
 * going black without shipping an environment map.
 */
public class FilamentView extends SurfaceView implements SurfaceHolder.Callback, Runnable {

    private static final float SUN_LUX = 90000f;
    private static final float AMBIENT = 7000f;
    /** An indoor studio HDRI, in lux, on top of the sun. */
    private static final float ENV_LUX = 3000000f;  // probe: absurd on purpose

    private Engine engine;
    private Renderer renderer;
    private Scene scene;
    private View view;
    private Camera camera;
    private SwapChain swapChain;
    private IndirectLight ambient;
    private Skybox skybox;
    private Texture envCubemap;
    private Texture envReflections;
    private IBLPrefilterContext prefilter;

    /** A decoded-or-not HDRI waiting for the render loop. */
    private byte[] pendingHdr;
    private boolean envPending;

    private final Handler handler = new Handler(Looper.getMainLooper());
    private boolean running;
    private int width = 1;
    private int height = 1;

    /** A model waiting to be uploaded on the render loop. */
    private byte[] pendingGltf;
    private String[] pendingUris;
    private byte[][] pendingData;
    private boolean modelPending;
    private FilamentAsset asset;
    private AssetLoader loader;
    private UbershaderProvider materials;

    /** Set once a model is in the scene, so the camera can frame it. */
    private float[] bounds;

    public FilamentView(Context context) {
        super(context);
        getHolder().addCallback(this);
        setFocusable(true);
    }

    @Override
    public void surfaceCreated(SurfaceHolder holder) {
        // The Java classes do not load their own natives: without these two
        // calls the first Engine.create() dies with UnsatisfiedLinkError.
        com.google.android.filament.Filament.init();
        com.google.android.filament.gltfio.Gltfio.init();
        // The IBL prefilter's natives live in filament-utils-jni, which no
        // other call in this app had loaded: the class that loads it is
        // Kotlin, so ask for the library directly instead.
        try {
            System.loadLibrary("filament-utils-jni");
        } catch (Throwable t) {
            SceneLog.line("filament: utils lib " + t);
        }
        try {
            start();
        } catch (Throwable t) {
            // A renderer that fails to start must not take the editor with it:
            // log it and leave the viewport empty so the harness still gets a
            // frame and a line that says what broke.
            SceneLog.line("filament: engine failed " + t);
        }
    }

    private void start() {
        // Force the OpenGL ES 3 backend. Filament prefers Vulkan when the
        // device advertises it, and the emulator's software Vulkan took the
        // whole emulator down three runs in a row; ES 3 is the path that both
        // the emulator and this phone are known to survive.
        engine = new Engine.Builder().backend(Engine.Backend.OPENGL).build();
        renderer = engine.createRenderer();
        scene = engine.createScene();
        view = engine.createView();
        camera = engine.createCamera(EntityManager.get().create());

        // A sun from the upper left with real cast shadows.
        // build() fills an existing entity in this version rather than
        // returning one.
        int sun = EntityManager.get().create();
        new LightManager.Builder(LightManager.Type.DIRECTIONAL)
                .color(1.0f, 0.96f, 0.90f)
                .intensity(SUN_LUX)
                .direction(-0.55f, -0.62f, -0.56f)
                .castShadows(true)
                .build(engine, sun);
        scene.addEntity(sun);

        // Ambient from a three band spherical harmonic: sky above, warm bounce
        // below. The array is nine coefficients, each red, green, blue, in the
        // order L00, L1-1, L10, L11, L2-2, L2-1, L20, L21, L22. Passing nine
        // floats where the JNI reads twenty seven is what turned the chair pink.
        float[] sh = {
            0.34f, 0.36f, 0.40f,     // L00, the average
            0.02f, 0.02f, 0.03f,     // L1-1
            0.16f, 0.17f, 0.20f,     // L10, light from above
            0.02f, 0.02f, 0.02f,     // L11
            0.0f, 0.0f, 0.0f,        // L2-2
            0.0f, 0.0f, 0.0f,        // L2-1
            0.02f, 0.02f, 0.02f,     // L20
            0.0f, 0.0f, 0.0f,        // L21
            0.0f, 0.0f, 0.0f,        // L22
        };
        ambient = new IndirectLight.Builder()
                .irradiance(3, sh)
                .intensity(AMBIENT)
                .build(engine);
        scene.setIndirectLight(ambient);

        skybox = new Skybox.Builder().color(0.93f, 0.90f, 0.86f, 1.0f).build(engine);
        scene.setSkybox(skybox);

        view.setScene(scene);
        view.setCamera(camera);
        view.setShadowingEnabled(true);
        view.setViewport(new Viewport(0, 0, width, height));

        camera.setProjection(32.0, (double) width / (double) Math.max(1, height),
                0.05, 200.0, Camera.Fov.VERTICAL);
        // Sunny 16 is an outdoor exposure; at a metre from an object it blows
        // the lit faces to white. Two stops down and it reads.
        camera.setExposure(16.0f, 1.0f / 250.0f, 100.0f);

        materials = new UbershaderProvider(engine);
        loader = new AssetLoader(engine, materials, EntityManager.get());

        addFloor();
        addWall();
        swapChain = engine.createSwapChain(getHolder().getSurface());
        SceneLog.line("filament: engine up surface " + width + "x" + height);
        running = true;
        handler.post(this);
        // Always leave a frame behind, even if nothing is tapped: the harness
        // and I both need to see what the renderer produced.
        handler.postDelayed(new Shot(this, "main"), 1500);
    }

    @Override
    public void surfaceChanged(SurfaceHolder holder, int format, int w, int h) {
        width = Math.max(1, w);
        height = Math.max(1, h);
        if (view != null) {
            view.setViewport(new Viewport(0, 0, width, height));
            camera.setProjection(32.0, (double) width / (double) height, 0.05, 200.0,
                    Camera.Fov.VERTICAL);
        }
        frameCamera();
    }

    @Override
    public void surfaceDestroyed(SurfaceHolder holder) {
        running = false;
        handler.removeCallbacks(this);
        // The swap chain dies with the surface; the engine is rebuilt when a
        // new one arrives, which is simpler than patching a half-dead engine.
        if (engine != null) {
            engine.destroy();
            engine = null;
            asset = null;
        }
    }

    @Override
    public void run() {
        if (!running || engine == null) {
            return;
        }
        if (modelPending) {
            uploadModel();
        }
        if (envPending) {
            applyEnvironment();
        }
        if (renderer.beginFrame(swapChain, System.nanoTime())) {
            renderer.render(view);
            renderer.endFrame();
        }
        // 30 frames a second, not 60: the emulator runs the CPU in software
        // and a busy render loop starves adb until the harness times out.
        handler.postDelayed(this, 33);
    }

    /**
     * A glTF and its external files, from the asset cache. Everything is handed
     * over as bytes because the loader must not touch the network.
     */
    public void setModel(byte[] gltf, String[] uris, byte[][] data) {
        pendingGltf = gltf;
        pendingUris = uris;
        pendingData = data;
        modelPending = true;
    }

    private void uploadModel() {
        modelPending = false;
        try {
            if (asset != null) {
                scene.removeEntities(asset.getEntities());
                loader.destroyAsset(asset);
                asset = null;
            }
            ByteBuffer gltfBuffer = ByteBuffer.allocateDirect(pendingGltf.length);
            gltfBuffer.put(pendingGltf);
            gltfBuffer.position(0);
            asset = loader.createAsset(gltfBuffer);
            if (asset == null) {
                SceneLog.line("filament: createAsset returned null");
                return;
            }
            ResourceLoader resources = new ResourceLoader(engine);
            for (int i = 0; i < pendingUris.length; i++) {
                ByteBuffer data = ByteBuffer.allocateDirect(pendingData[i].length);
                data.put(pendingData[i]);
                data.position(0);
                resources.addResourceData(pendingUris[i], data);
            }
            resources.loadResources(asset);
            scene.addEntities(asset.getEntities());
            com.google.android.filament.Box box = asset.getBoundingBox();
            float[] centre = box.getCenter();
            float[] half = box.getHalfExtent();
            bounds = new float[] {
                centre[0] - half[0], centre[1] - half[1], centre[2] - half[2],
                centre[0] + half[0], centre[1] + half[1], centre[2] + half[2],
            };
            SceneLog.line("filament: model " + asset.getEntities().length + " entities box "
                    + bounds[0] + "," + bounds[1] + "," + bounds[2] + " .. "
                    + bounds[3] + "," + bounds[4] + "," + bounds[5]);
            frameCamera();
        } catch (Throwable t) {
            SceneLog.line("filament: model failed " + t);
        }
    }

    /**
     * A floor, as a one-quad glTF generated here.
     *
     * Filament draws nothing without a compiled material, and we have no
     * material compiler on the device. gltfio's ubershader can make one from a
     * glTF, so the floor is a glTF: four positions, four normals, six indices.
     * Without it the furniture floats and has nothing to cast a shadow on.
     */
    private void addFloor() {
        try {
            byte[] gltf = floorGltf().getBytes("UTF-8");
            ByteBuffer json = ByteBuffer.allocateDirect(gltf.length);
            json.put(gltf);
            json.position(0);
            FilamentAsset floor = loader.createAsset(json);
            if (floor == null) {
                SceneLog.line("filament: floor asset null");
                return;
            }
            ResourceLoader resources = new ResourceLoader(engine);
            ByteBuffer bin = ByteBuffer.allocateDirect(floorBin().length);
            bin.put(floorBin());
            bin.position(0);
            resources.addResourceData("floor.bin", bin);
            resources.loadResources(floor);
            scene.addEntities(floor.getEntities());
            SceneLog.line("filament: floor " + floor.getEntities().length + " entities 60x60");
        } catch (Throwable t) {
            SceneLog.line("filament: floor failed " + t);
        }
    }

    /** The floor quad: 8x8 units at y = 0, one material, no textures. */
    /**
     * A wall behind the chair, so the floor ends somewhere.
     *
     * Same one-quad glTF as the floor, wound so its normal faces the camera.
     * The numbers are duplicated rather than shared: the floor works and I am
     * not touching it to save four lines.
     */
    private void addWall() {
        try {
            byte[] gltf = wallGltf().getBytes("UTF-8");
            ByteBuffer json = ByteBuffer.allocateDirect(gltf.length);
            json.put(gltf);
            json.position(0);
            FilamentAsset wall = loader.createAsset(json);
            if (wall == null) {
                SceneLog.line("filament: wall asset null");
                return;
            }
            ResourceLoader resources = new ResourceLoader(engine);
            ByteBuffer bin = ByteBuffer.allocateDirect(wallBin().length);
            bin.put(wallBin());
            bin.position(0);
            resources.addResourceData("wall.bin", bin);
            resources.loadResources(wall);
            scene.addEntities(wall.getEntities());
            SceneLog.line("filament: wall " + wall.getEntities().length + " entities 30x8");
        } catch (Throwable t) {
            SceneLog.line("filament: wall failed " + t);
        }
    }

    private static String wallGltf() {
        return "{"
                + "\"asset\":{\"version\":\"2.0\"},"
                + "\"scene\":0,"
                + "\"scenes\":[{\"nodes\":[0]}],"
                + "\"nodes\":[{\"mesh\":0}],"
                + "\"meshes\":[{\"primitives\":[{\"attributes\":{\"POSITION\":0,"
                + "\"NORMAL\":1},\"indices\":2,\"material\":0}]}],"
                + "\"materials\":[{\"name\":\"wall\",\"pbrMetallicRoughness\":{"
                + "\"baseColorFactor\":[0.80,0.76,0.70,1.0],"
                + "\"metallicFactor\":0.0,\"roughnessFactor\":0.9}}],"
                + "\"buffers\":[{\"uri\":\"wall.bin\",\"byteLength\":108}],"
                + "\"bufferViews\":["
                + "{\"buffer\":0,\"byteOffset\":0,\"byteLength\":48,\"target\":34962},"
                + "{\"buffer\":0,\"byteOffset\":48,\"byteLength\":48,\"target\":34962},"
                + "{\"buffer\":0,\"byteOffset\":96,\"byteLength\":12,\"target\":34963}],"
                + "\"accessors\":["
                + "{\"bufferView\":0,\"componentType\":5126,\"count\":4,\"type\":\"VEC3\","
                + "\"min\":[-15.0,0.0,-3.0],\"max\":[15.0,8.0,-3.0]},"
                + "{\"bufferView\":1,\"componentType\":5126,\"count\":4,\"type\":\"VEC3\"},"
                + "{\"bufferView\":2,\"componentType\":5123,\"count\":6,\"type\":\"SCALAR\"}]"
                + "}";
    }

    private static byte[] wallBin() {
        java.nio.ByteBuffer b = java.nio.ByteBuffer.allocate(108);
        b.order(java.nio.ByteOrder.LITTLE_ENDIAN);
        float[] positions = {-15f, 0f, -3f, 15f, 0f, -3f, 15f, 8f, -3f, -15f, 8f, -3f};
        for (int i = 0; i < positions.length; i++) {
            b.putFloat(positions[i]);
        }
        for (int i = 0; i < 4; i++) {
            b.putFloat(0f);
            b.putFloat(0f);
            b.putFloat(1f);
        }
        // Counter-clockwise seen from +z, which is where the camera stands.
        short[] indices = {0, 1, 2, 0, 2, 3};
        for (int i = 0; i < indices.length; i++) {
            b.putShort(indices[i]);
        }
        return b.array();
    }

    private static String floorGltf() {
        return "{"
                + "\"asset\":{\"version\":\"2.0\"},"
                + "\"scene\":0,"
                + "\"scenes\":[{\"nodes\":[0]}],"
                + "\"nodes\":[{\"mesh\":0}],"
                + "\"meshes\":[{\"primitives\":[{\"attributes\":{\"POSITION\":0,"
                + "\"NORMAL\":1},\"indices\":2,\"material\":0}]}],"
                + "\"materials\":[{\"name\":\"floor\",\"pbrMetallicRoughness\":{"
                + "\"baseColorFactor\":[0.42,0.34,0.26,1.0],"
                + "\"metallicFactor\":0.0,\"roughnessFactor\":0.72}}],"
                + "\"buffers\":[{\"uri\":\"floor.bin\",\"byteLength\":108}],"
                + "\"bufferViews\":["
                + "{\"buffer\":0,\"byteOffset\":0,\"byteLength\":48,\"target\":34962},"
                + "{\"buffer\":0,\"byteOffset\":48,\"byteLength\":48,\"target\":34962},"
                + "{\"buffer\":0,\"byteOffset\":96,\"byteLength\":12,\"target\":34963}],"
                + "\"accessors\":["
                + "{\"bufferView\":0,\"componentType\":5126,\"count\":4,\"type\":\"VEC3\","
                + "\"min\":[-30.0,0.0,-30.0],\"max\":[30.0,0.0,30.0]},"
                + "{\"bufferView\":1,\"componentType\":5126,\"count\":4,\"type\":\"VEC3\"},"
                + "{\"bufferView\":2,\"componentType\":5123,\"count\":6,\"type\":\"SCALAR\"}]"
                + "}";
    }

    /** The floor's vertex data: positions, then normals, then indices. */
    private static byte[] floorBin() {
        java.nio.ByteBuffer b = java.nio.ByteBuffer.allocate(108);
        b.order(java.nio.ByteOrder.LITTLE_ENDIAN);
        // 60 by 60: at 8 the far edge cut a diagonal line across the frame
        // that read as a table edge rather than a room.
        float[] positions = {-30f, 0f, -30f, 30f, 0f, -30f, 30f, 0f, 30f, -30f, 0f, 30f};
        for (int i = 0; i < positions.length; i++) {
            b.putFloat(positions[i]);
        }
        for (int i = 0; i < 4; i++) {
            b.putFloat(0f);
            b.putFloat(1f);
            b.putFloat(0f);
        }
        // Wound counter-clockwise seen from above: the first version faced
        // down, so the floor was culled and the chair floated.
        short[] indices = {0, 2, 1, 0, 3, 2};
        for (int i = 0; i < indices.length; i++) {
            b.putShort(indices[i]);
        }
        return b.array();
    }

    /** Frames whatever is in the scene from the same three quarter view. */
    private void frameCamera() {
        if (camera == null) {
            return;
        }
        float cx = 0f, cy = 1.2f, cz = 0f, size = 2.5f;
        if (bounds != null) {
            cx = (bounds[0] + bounds[3]) * 0.5f;
            cy = (bounds[1] + bounds[4]) * 0.5f;
            cz = (bounds[2] + bounds[5]) * 0.5f;
            size = Math.max(bounds[3] - bounds[0], Math.max(bounds[4] - bounds[1],
                    bounds[5] - bounds[2]));
            if (size <= 0f) {
                size = 2.5f;
            }
        }
        double dist = size * 2.1;
        double yaw = 2.3;
        double pitch = 0.30;
        double ex = cx + Math.cos(yaw) * Math.cos(pitch) * dist;
        double ey = cy + Math.sin(pitch) * dist;
        double ez = cz + Math.sin(yaw) * Math.cos(pitch) * dist;
        camera.lookAt(ex, ey, ez, cx, cy, cz, 0.0, 1.0, 0.0);
    }

    /** Writes the surface to a PNG in the app's files dir, for the harness. */
    /**
     * A Radiance .hdr file, from the asset cache. Prefiltered on the render
     * loop: the equirectangular image becomes a cubemap, the cubemap becomes
     * the specular chain, and the whole thing replaces the hand written
     * spherical harmonic as the scene's indirect light.
     */
    public void setEnvironment(byte[] hdr) {
        pendingHdr = hdr;
        envPending = true;
    }

    private void applyEnvironment() {
        envPending = false;
        byte[] bytes = pendingHdr;
        pendingHdr = null;
        if (bytes == null || engine == null) {
            return;
        }
        try {
            HdrImage img = HdrImage.decode(bytes, true);
            SceneLog.line("filament: hdr " + img.width + "x" + img.height
                    + " " + bytes.length + " bytes");
            FloatBuffer buf = ByteBuffer.allocateDirect(img.rgb.length * 4)
                    .order(ByteOrder.nativeOrder()).asFloatBuffer();
            buf.put(img.rgb);
            buf.position(0);
            // The prefilter insists the equirectangular source carries a full
            // mip chain: log2(width) + 1 levels, all of them allocated, and
            // generated from the level zero upload below.
            int levels = 1;
            while ((1 << (levels - 1)) < img.width) {
                levels++;
            }
            Texture equirect = new Texture.Builder()
                    .sampler(Texture.Sampler.SAMPLER_2D)
                    .width(img.width)
                    .height(img.height)
                    .format(Texture.InternalFormat.RGB16F)
                    .levels(levels)
                    .usage(Texture.Usage.DEFAULT | Texture.Usage.GEN_MIPMAPPABLE)
                    .build(engine);
            // The nine argument form: level, x, y, z, width, height, depth.
            equirect.setImage(engine, 0, 0, 0, 0, img.width, img.height, 1,
                    new Texture.PixelBufferDescriptor(buf, Texture.Format.RGB, Texture.Type.FLOAT));
            equirect.generateMipmaps(engine);

            prefilter = new IBLPrefilterContext(engine);
            IBLPrefilterContext.EquirectangularToCubemap toCube =
                    new IBLPrefilterContext.EquirectangularToCubemap(prefilter);
            Texture cube = toCube.run(equirect);
            toCube.destroy();
            IBLPrefilterContext.SpecularFilter toSpecular =
                    new IBLPrefilterContext.SpecularFilter(prefilter);
            Texture refl = toSpecular.run(cube);
            toSpecular.destroy();
            engine.destroyTexture(equirect);

            // Irradiance from the same cubemap: with reflections alone the
            // shadow side stayed black, because the diffuse term then reads
            // the tail of the specular chain.
            IndirectLight next = new IndirectLight.Builder()
                    .irradiance(cube)
                    .reflections(refl)
                    .intensity(ENV_LUX)
                    .build(engine);
            scene.setIndirectLight(next);
            // Probe: if the environment cubemap has data, the background
            // becomes the studio HDRI. If it stays black, the upload is bad.
            Skybox probe = new Skybox.Builder().environment(cube).build(engine);
            scene.setSkybox(probe);
            SceneLog.line("filament: env probe skybox from cubemap");
            if (ambient != null) {
                engine.destroyIndirectLight(ambient);
            }
            if (envReflections != null) {
                engine.destroyTexture(envReflections);
            }
            if (envCubemap != null) {
                engine.destroyTexture(envCubemap);
            }
            ambient = next;
            envReflections = refl;
            envCubemap = cube;
            SceneLog.line("filament: env up " + ENV_LUX + " lux");
        } catch (Throwable t) {
            // Keep the harmonic ambient rather than losing all fill light.
            SceneLog.line("filament: env failed " + t + "\n"
                    + android.util.Log.getStackTraceString(t));
        }
    }

    public void capture(final String name) {
        if (getWidth() == 0 || getHeight() == 0) {
            SceneLog.line("filament: capture " + name + " skipped, no surface");
            return;
        }
        final Bitmap bitmap = Bitmap.createBitmap(getWidth(), getHeight(), Bitmap.Config.ARGB_8888);
        PixelCopy.request(this, bitmap, new CopyDone(this, bitmap, name),
                new Handler(Looper.getMainLooper()));
    }

    /**
     * The editor as a whole: the view tree drawn into a bitmap, with the
     * surface pasted back in where it sits.
     *
     * The emulator's screencap comes back blank for the app's window on this
     * image, so the only honest picture of the editor is one the app draws
     * itself. A SurfaceView is a separate layer and draws nothing into a
     * canvas, which is why the viewport has to be pasted in.
     */
    void writeWindow(String name, Bitmap surface) {
        // Fully qualified: this file already imports Filament's own View.
        android.view.View root = getRootView();
        if (root == null || root.getWidth() == 0) {
            return;
        }
        try {
            Bitmap whole = Bitmap.createBitmap(root.getWidth(), root.getHeight(),
                    Bitmap.Config.ARGB_8888);
            Canvas canvas = new Canvas(whole);
            int[] here = new int[2];
            int[] top = new int[2];
            getLocationInWindow(here);
            root.getLocationInWindow(top);
            root.draw(canvas);
            canvas.drawBitmap(surface, here[0] - top[0], here[1] - top[1], null);
            ByteArrayOutputStream png = new ByteArrayOutputStream();
            whole.compress(Bitmap.CompressFormat.PNG, 100, png);
            File out = new File(getContext().getFilesDir(), "frame-win-" + name + ".png");
            FileOutputStream file = new FileOutputStream(out);
            file.write(png.toByteArray());
            file.close();
            SceneLog.line("filament: window " + name + " " + whole.getWidth() + "x"
                    + whole.getHeight() + " at " + (here[0] - top[0]) + ","
                    + (here[1] - top[1]) + " " + png.size() + " bytes");
        } catch (Throwable t) {
            SceneLog.line("filament: window failed " + t);
        }
    }

    /** A delayed capture, as a named class: no lambdas in this toolchain. */
    static final class Shot implements Runnable {
        private final FilamentView owner;
        private final String name;

        Shot(FilamentView owner, String name) {
            this.owner = owner;
            this.name = name;
        }

        public void run() {
            owner.capture(name);
        }
    }

    /** PixelCopy's callback; a named class because this toolchain has no lambdas. */
    static final class CopyDone implements PixelCopy.OnPixelCopyFinishedListener {
        private final FilamentView owner;
        private final Bitmap bitmap;
        private final String name;

        CopyDone(FilamentView owner, Bitmap bitmap, String name) {
            this.owner = owner;
            this.bitmap = bitmap;
            this.name = name;
        }

        public void onPixelCopyFinished(int result) {
            if (result != PixelCopy.SUCCESS) {
                SceneLog.line("filament: copy " + name + " failed " + result);
                return;
            }
            try {
                File out = new File(owner.getContext().getFilesDir(), "frame-" + name + ".png");
                ByteArrayOutputStream png = new ByteArrayOutputStream();
                bitmap.compress(Bitmap.CompressFormat.PNG, 100, png);
                FileOutputStream file = new FileOutputStream(out);
                file.write(png.toByteArray());
                file.close();
                SceneLog.line("filament: frame " + name + " " + bitmap.getWidth() + "x"
                        + bitmap.getHeight() + " " + png.size() + " bytes");
                owner.writeWindow(name, bitmap);
            } catch (IOException e) {
                SceneLog.line("filament: write " + name + " failed " + e);
            }
        }
    }
}
