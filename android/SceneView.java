package com.mostafa.scenestudiorust;

import android.content.Context;
import android.opengl.GLES20;
import android.opengl.GLUtils;
import android.opengl.GLSurfaceView;
import android.opengl.Matrix;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.FloatBuffer;
import java.nio.ShortBuffer;
import java.util.HashMap;
import java.util.Map;
import javax.microedition.khronos.egl.EGLConfig;
import javax.microedition.khronos.opengles.GL10;

/**
 * The scene, in a SurfaceView with an EGL context the platform manages.
 *
 * GLSurfaceView owns the surface lifecycle, the context and the render thread,
 * which is the part that cost us a day when it was hand-rolled. What is left
 * here is the scene: a ground grid and the objects, lit by one sun.
 */
public class SceneView extends GLSurfaceView {
    /** Where a read-back frame goes, for a screen that cannot be photographed. */
    public interface FrameSink {
        void onFrame(android.graphics.Bitmap frame);
    }

    private final Scene scene;
    private final SceneRenderer renderer;
    private FrameSink sink;

    public SceneView(Context context, Scene scene) {
        super(context);
        this.scene = scene;
        setEGLContextClientVersion(2);
        renderer = new SceneRenderer(scene, this);
        setRenderer(renderer);
        // Continuous, because a viewport that only redraws when something is
        // dirty has nothing to hand a read-back at an arbitrary moment.
        setRenderMode(GLSurfaceView.RENDERMODE_CONTINUOUSLY);
    }

    public void setFrameSink(FrameSink sink) {
        this.sink = sink;
        renderer.grab = sink != null;
    }

    /** Hands a read-back to the sink on the UI thread. Named, not anonymous. */
    /**
     * Hand the renderer a texture it did not build. Called from the loader
     * thread; the upload happens on the GL thread in the next frame, which is
     * the only place a texture may be created.
     */
    public void setFloorTexture(byte[] jpg) {
        renderer.setFloorTexture(jpg);
    }

    static class Deliver implements Runnable {
        private final FrameSink sink;
        private final android.graphics.Bitmap frame;

        Deliver(FrameSink sink, android.graphics.Bitmap frame) {
            this.sink = sink;
            this.frame = frame;
        }

        public void run() {
            sink.onFrame(frame);
        }
    }

    static class SceneRenderer implements GLSurfaceView.Renderer {
        private final Scene scene;
        private final SceneView view;
        boolean grab;
        private int surfW, surfH;
        private int prog;
        private int aPos, aNrm, uMvp, uModel, uColor, uSun, uEye, uBg, uFade, uGlow;
        private int uShadowMap, uLightMvp, uShadowsOn;
        private int uTex, uTexMode, uTexScale;
        private int texWood, texPlaster;
        /** A texture fetched from the asset library, uploaded on the GL thread. */
        private int floorTex = 0;
        private byte[] pendingTex;
        private byte[] floorTexBytes;
        /** The sun's own view of the room, and the depth map it leaves behind. */
        private static final int SHADOW_SIZE = 1024;
        private int shadowFbo = 0, shadowTex = 0, shadowColor = 0;
        private boolean shadowsOn = false;
        private boolean shadowPassLogged;
        private int depthProg, dPos, dMvp;
        private float[] lightProj = new float[16], lightView = new float[16];
        private float[] lightVp = new float[16];
        private int uSky, uGround, uShadow, uCenter, uRadius;
        private final Map<Integer, Mesh> meshes = new HashMap<Integer, Mesh>();
        private Mesh grid;
        private final float[] proj = new float[16];
        private final float[] viewM = new float[16];
        private final float[] vp = new float[16];
        private final float[] model = new float[16];
        private final float[] mvp = new float[16];
        private long lastFrameMs;
        private int frames;
        private long windowStart;

        SceneRenderer(Scene scene, SceneView view) {
            this.scene = scene;
            this.view = view;
        }

        private static final String VS =
            "uniform mat4 u_mvp;\n"
            + "uniform mat4 u_model;\n"
            + "attribute vec3 a_pos;\n"
            + "attribute vec3 a_nrm;\n"
            + "varying vec3 v_nrm;\n"
            + "varying vec3 v_pos;\n"
            + "void main() {\n"
            + "  v_nrm = mat3(u_model) * a_nrm;\n"
            + "  v_pos = (u_model * vec4(a_pos, 1.0)).xyz;\n"
            + "  gl_Position = u_mvp * vec4(a_pos, 1.0);\n"
            + "}\n";

        private static final String DEPTH_VS =
            "attribute vec3 a_pos;\n"
            + "uniform mat4 u_mvp;\n"
            + "void main() {\n"
            + "  gl_Position = u_mvp * vec4(a_pos, 1.0);\n"
            + "}\n";

        private static final String FS =
            "precision mediump float;\n"
            + "varying vec3 v_nrm;\n"
            + "varying vec3 v_pos;\n"
            + "uniform vec3 u_color;\n"
            + "uniform vec3 u_sun;\n"
            + "uniform vec3 u_eye;\n"
            + "uniform vec3 u_bg;\n"
            + "uniform vec3 u_sky;\n"
            + "uniform vec3 u_ground;\n"
            + "uniform float u_fade;\n"
            + "uniform float u_shadow;\n"
            + "uniform float u_glow;\n"
            + "uniform sampler2D u_tex;\n"
            + "uniform float u_tex_mode;\n"
            + "uniform float u_tex_scale;\n"
            + "uniform sampler2D u_shadow_map;\n"
            + "uniform mat4 u_light_mvp;\n"
            + "uniform float u_shadows_on;\n"
            + "uniform vec3 u_center;\n"
            + "uniform float u_radius;\n"
            + "void main() {\n"
            // Two-sided lighting: a wall seen from inside is lit like a wall,
            // not like a black hole. Without this the room's own faces read as
            // dark slabs whenever the winding faces away from the eye.
            + "  vec3 n = normalize(v_nrm);\n"
            + "  if (dot(n, u_eye - v_pos) < 0.0) { n = -n; }\n"
            // Light from the sky above and bounced light from the floor below:
            // the thing that stops a lit box looking like a flat cut-out.
            + "  vec3 amb = mix(u_ground, u_sky, clamp(n.y * 0.5 + 0.5, 0.0, 1.0));\n"
            + "  float d = max(dot(n, u_sun), 0.0);\n"
            // A real cast shadow. The room is drawn once from the sun into a
            // depth map and every lit fragment asks that map whether something
            // stands between it and the sun. The depth is packed into the four
            // channels of an ordinary colour texture: a depth texture came back
            // complete but empty on this driver, and a colour texture works
            // everywhere.
            + "  float sh = 1.0;\n"
            + "  if (u_shadows_on > 0.5) {\n"
            + "    vec4 sp = u_light_mvp * vec4(v_pos, 1.0);\n"
            + "    vec3 pc = sp.xyz / sp.w * 0.5 + 0.5;\n"
            + "    if (pc.x > 0.0 && pc.x < 1.0 && pc.y > 0.0 && pc.y < 1.0 && pc.z < 1.0) {\n"
            + "      vec4 u = vec4(1.0, 0.0039215686, 0.000015378700, 0.0000000602674);\n"
            // A fixed bias either leaves acne on the objects or detaches their
            // shadows from their feet. Scaling it by how edge-on the surface is
            // to the sun fixes both at once.
            + "      float bias = 0.004 + 0.030 * (1.0 - max(dot(n, u_sun), 0.0));\n"
            // Nine taps a texel apart: four was a stair-step at this size.
            + "      float k = 0.0;\n"
            + "      for (int j = -1; j <= 1; j++) {\n"
            + "        for (int i2 = -1; i2 <= 1; i2++) {\n"
            + "          vec2 o = vec2(float(i2), float(j)) * 0.00098;\n"
            + "          if (pc.z - bias > dot(texture2D(u_shadow_map, pc.xy + o), u)) { k += 1.0; }\n"
            + "        }\n"
            + "      }\n"
            + "      sh = mix(1.0, 0.30, k * 0.1111);\n"
            + "    }\n"
            + "  }\n"
            // A grain on the floor and a mottle on the wall. Flat colour is
            // what makes a room read as a diagram.
            + "  vec3 albedo = u_color;\n"
            + "  if (u_tex_mode > 0.5) {\n"
            + "    vec2 uv = v_pos.xz * u_tex_scale;\n"
            + "    if (u_tex_mode > 1.5) { uv = v_pos.xy * u_tex_scale; }\n"
            + "    albedo = u_color * (0.80 + 0.36 * texture2D(u_tex, uv).rgb);\n"
            + "  }\n"
            + "  vec3 lit = albedo * (amb + d * 0.9 * sh);\n"
            + "  vec3 v = normalize(u_eye - v_pos);\n"
            + "  vec3 h = normalize(u_sun + v);\n"
            + "  float s = pow(max(dot(n, h), 0.0), 48.0) * 0.20;\n"
            + "  float dist = length(u_eye - v_pos);\n"
            + "  float fade = u_fade * clamp((dist - 8.0) / 16.0, 0.0, 1.0);\n"
            // The lamp's light, added over whatever is already there: a warm
            // pool on the floor and a soft glow on the wall behind it.
            + "  if (u_glow > 0.5) {\n"
            + "    float gd = length(v_pos - u_center);\n"
            + "    float ga = smoothstep(u_radius, 0.0, gd);\n"
            + "    gl_FragColor = vec4(vec3(1.0, 0.84, 0.60) * ga * 0.20, 1.0);\n"
            + "  } else if (u_shadow > 0.5) {\n"
            // A soft disc under each object: what makes furniture sit on a
            // floor instead of hover over it.
            + "    float dd = length(v_pos - u_center);\n"
            + "    float a = smoothstep(u_radius, u_radius * 0.20, dd);\n"
            + "    gl_FragColor = vec4(vec3(0.26, 0.22, 0.19), a * 0.40);\n"
            + "  } else {\n"
            + "    gl_FragColor = vec4(mix(lit + s, u_bg, fade), 1.0);\n"
            + "  }\n"
            + "}\n";

        @Override
        public void onSurfaceCreated(GL10 unused, EGLConfig config) {
            // The viewport sits on a warm off-white page, so the scene's own
            // background belongs to the same family rather than reading as a
            // dark hole cut in a light card.
            GLES20.glClearColor(0.949f, 0.922f, 0.875f, 1f);
            GLES20.glEnable(GLES20.GL_DEPTH_TEST);
            GLES20.glDisable(GLES20.GL_CULL_FACE);
            prog = build(VS, FS);
            aPos = GLES20.glGetAttribLocation(prog, "a_pos");
            aNrm = GLES20.glGetAttribLocation(prog, "a_nrm");
            uMvp = GLES20.glGetUniformLocation(prog, "u_mvp");
            uModel = GLES20.glGetUniformLocation(prog, "u_model");
            uColor = GLES20.glGetUniformLocation(prog, "u_color");
            uSun = GLES20.glGetUniformLocation(prog, "u_sun");
            uEye = GLES20.glGetUniformLocation(prog, "u_eye");
            uBg = GLES20.glGetUniformLocation(prog, "u_bg");
            uFade = GLES20.glGetUniformLocation(prog, "u_fade");
            uSky = GLES20.glGetUniformLocation(prog, "u_sky");
            uGround = GLES20.glGetUniformLocation(prog, "u_ground");
            uShadow = GLES20.glGetUniformLocation(prog, "u_shadow");
            uGlow = GLES20.glGetUniformLocation(prog, "u_glow");
            uShadowMap = GLES20.glGetUniformLocation(prog, "u_shadow_map");
            uLightMvp = GLES20.glGetUniformLocation(prog, "u_light_mvp");
            uShadowsOn = GLES20.glGetUniformLocation(prog, "u_shadows_on");
            uTex = GLES20.glGetUniformLocation(prog, "u_tex");
            uTexMode = GLES20.glGetUniformLocation(prog, "u_tex_mode");
            uTexScale = GLES20.glGetUniformLocation(prog, "u_tex_scale");
            SceneLog.line("renderer: shadow uniforms map " + uShadowMap + " light " + uLightMvp
                    + " on " + uShadowsOn);
            uCenter = GLES20.glGetUniformLocation(prog, "u_center");
            uRadius = GLES20.glGetUniformLocation(prog, "u_radius");
            meshes.clear();
            grid = new Mesh(gridVerts());
            depthProg = buildDepthProgram();
            shadowsOn = depthProg != 0 && buildShadowMap();
            if (texWood == 0) {
                texWood = makeTexture(7, true);
                texPlaster = makeTexture(11, false);
            }
            floorTex = 0;
            if (floorTexBytes != null) {
                pendingTex = floorTexBytes;
            }
            SceneLog.line("renderer: program " + prog + " attributes " + aPos + "," + aNrm);
        }

        @Override
        public void onSurfaceChanged(GL10 unused, int w, int h) {
            surfW = w;
            surfH = h;
            GLES20.glViewport(0, 0, w, h);
            float aspect = h > 0 ? (float) w / (float) h : 1f;
            // 32 degrees rather than 45: a narrow lens from further back keeps
            // the near chair from swelling to twice the table's size, which is
            // what a wide lens in a short wide viewport does.
            Matrix.perspectiveM(proj, 0, 32f, aspect, 0.5f, 80f);
            fit(aspect);
            SceneLog.line("renderer: surface " + w + "x" + h + " distance " + scene.camDist
                    + " look " + scene.lookX + "," + scene.lookY + "," + scene.lookZ);
        }

        /**
         * Frames the scene in whatever viewport it has been given.
         *
         * The box is measured from the meshes, the distance is the one where
         * the box fits both ways, and the camera looks at the middle of the
         * box. A wider viewport gets a closer camera by itself.
         */
        private void fit(float aspect) {
            float[] b = scene.bounds();
            if (b == null) {
                return;
            }
            float cx = (b[0] + b[3]) * 0.5f;
            float cy = (b[1] + b[4]) * 0.5f;
            float cz = (b[2] + b[5]) * 0.5f;
            float hx = (b[3] - b[0]) * 0.5f;
            float hy = (b[4] - b[1]) * 0.5f;
            float hz = (b[5] - b[2]) * 0.5f;
            scene.lookX = cx;
            scene.lookY = cy;
            scene.lookZ = cz;
            double vHalf = Math.toRadians(16.0);
            double hHalf = Math.atan(Math.tan(vHalf) * aspect);
            float c = Math.abs((float) Math.cos(scene.camYaw));
            float sn = Math.abs((float) Math.sin(scene.camYaw));
            float halfW = hx * c + hz * sn;
            float byHeight = (float) (hy / Math.tan(vHalf));
            float byWidth = (float) (halfW / Math.tan(hHalf));
            scene.camDist = Math.max(byHeight, byWidth) * 1.18f;
        }

        /**
         * A small procedural texture, generated in code rather than shipped as
         * an asset: a wood grain for the floor and a plaster mottle for the
         * wall. 256 on a side so it repeats cleanly everywhere.
         */
        private int makeTexture(int seed, boolean wood) {
            int n = 256;
            java.util.Random rnd = new java.util.Random(seed);
            byte[] px = new byte[n * n * 3];
            float[] tone = new float[8];
            for (int i = 0; i < tone.length; i++) {
                tone[i] = 0.80f + rnd.nextFloat() * 0.30f;
            }
            int plank = wood ? n / 6 : n;
            for (int y = 0; y < n; y++) {
                for (int x = 0; x < n; x++) {
                    float v;
                    if (wood) {
                        float g = (float) (Math.sin(x * 0.09 + Math.sin(y * 0.03) * 2.4) * 0.5 + 0.5);
                        v = tone[Math.min(tone.length - 1, x / plank)] * (0.82f + 0.18f * g);
                        if (x % plank == 0) {
                            v *= 0.62f;
                        }
                    } else {
                        float w = (float) (Math.sin(x * 0.031 + y * 0.017) * 0.5
                                + Math.sin(y * 0.047 - x * 0.013) * 0.5);
                        v = 1.0f + w * 0.07f;
                    }
                    v += (rnd.nextFloat() - 0.5f) * 0.05f;
                    if (v < 0f) { v = 0f; }
                    if (v > 1f) { v = 1f; }
                    int k = (y * n + x) * 3;
                    px[k] = (byte) (v * 255f);
                    px[k + 1] = (byte) (v * (wood ? 0.84f : 0.98f) * 255f);
                    px[k + 2] = (byte) (v * (wood ? 0.66f : 0.95f) * 255f);
                }
            }
            int[] id = new int[1];
            GLES20.glGenTextures(1, id, 0);
            GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, id[0]);
            java.nio.ByteBuffer bb = java.nio.ByteBuffer.allocateDirect(px.length);
            bb.order(java.nio.ByteOrder.nativeOrder());
            bb.put(px);
            bb.position(0);
            GLES20.glTexImage2D(GLES20.GL_TEXTURE_2D, 0, GLES20.GL_RGB, n, n, 0,
                    GLES20.GL_RGB, GLES20.GL_UNSIGNED_BYTE, bb);
            GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_MIN_FILTER,
                    GLES20.GL_LINEAR_MIPMAP_LINEAR);
            GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_MAG_FILTER,
                    GLES20.GL_LINEAR);
            GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_WRAP_S,
                    GLES20.GL_REPEAT);
            GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_WRAP_T,
                    GLES20.GL_REPEAT);
            GLES20.glGenerateMipmap(GLES20.GL_TEXTURE_2D);
            GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, 0);
            SceneLog.line("renderer: texture " + (wood ? "wood" : "plaster") + " id " + id[0]);
            return id[0];
        }

        /**
         * Hand the renderer a jpg it did not build. Called from the loader
         * thread; the upload happens on the GL thread in the next frame, which
         * is the only place a texture may be created.
         */
        public void setFloorTexture(byte[] jpg) {
            pendingTex = jpg;
        }

        /** Upload a fetched texture, once, on the GL thread. */
        private void uploadPendingTexture() {
            byte[] jpg = pendingTex;
            if (jpg == null) {
                return;
            }
            pendingTex = null;
            android.graphics.Bitmap bm = android.graphics.BitmapFactory
                    .decodeByteArray(jpg, 0, jpg.length);
            if (bm == null) {
                SceneLog.line("renderer: texture decode failed " + jpg.length + " bytes");
                return;
            }
            int[] id = new int[1];
            GLES20.glGenTextures(1, id, 0);
            GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, id[0]);
            GLUtils.texImage2D(GLES20.GL_TEXTURE_2D, 0, bm, 0);
            GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_MIN_FILTER,
                    GLES20.GL_LINEAR_MIPMAP_LINEAR);
            GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_MAG_FILTER,
                    GLES20.GL_LINEAR);
            GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_WRAP_S,
                    GLES20.GL_REPEAT);
            GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_WRAP_T,
                    GLES20.GL_REPEAT);
            GLES20.glGenerateMipmap(GLES20.GL_TEXTURE_2D);
            GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, 0);
            floorTex = id[0];
            floorTexBytes = jpg;
            SceneLog.line("renderer: texture uploaded " + bm.getWidth() + "x" + bm.getHeight()
                    + " id " + id[0]);
            bm.recycle();
        }

        /** Bind a texture for the next draws, or unbind one, and how to map it. */
        private void useTexture(int id, int mode, float scale) {
            GLES20.glActiveTexture(GLES20.GL_TEXTURE0);
            GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, id);
            GLES20.glUniform1f(uTexMode, mode);
            GLES20.glUniform1f(uTexScale, scale);
        }

        /**
         * A tiny depth-only program: it packs gl_FragCoord.z into the four
         * channels of the colour buffer, which is the one way to keep depth
         * that every ES2 driver agrees on.
         */
        private int buildDepthProgram() {
            // highp in the fragment shader is optional in ES2. If this driver
            // refuses the program, build() returns 0 and the room simply renders
            // unshadowed: a missing shadow is better than a black screen.
            String prec = "highp";
            String fs = "precision " + prec + " float;\n"
                    + "void main() {\n"
                    + "  vec4 e = vec4(1.0, 255.0, 65025.0, 16581375.0) * gl_FragCoord.z;\n"
                    + "  e = fract(e);\n"
                    + "  e -= e.yzww * vec4(0.0039215686, 0.0039215686, 0.0039215686, 0.0);\n"
                    + "  gl_FragColor = e;\n"
                    + "}\n";
            int p = build(DEPTH_VS, fs);
            SceneLog.line("renderer: depth program " + p + " precision " + prec);
            if (p == 0) {
                return 0;
            }
            dPos = GLES20.glGetAttribLocation(p, "a_pos");
            dMvp = GLES20.glGetUniformLocation(p, "u_mvp");
            return p;
        }

        /**
         * The shadow map: an ordinary RGBA texture the sun's view is rendered
         * into, plus a depth renderbuffer so that pass has something to test
         * against.
         */
        private boolean buildShadowMap() {
            int[] t = new int[1];
            GLES20.glGenTextures(1, t, 0);
            shadowTex = t[0];
            GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, shadowTex);
            GLES20.glTexImage2D(GLES20.GL_TEXTURE_2D, 0, GLES20.GL_RGBA, SHADOW_SIZE,
                    SHADOW_SIZE, 0, GLES20.GL_RGBA, GLES20.GL_UNSIGNED_BYTE, null);
            GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_MIN_FILTER,
                    GLES20.GL_NEAREST);
            GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_MAG_FILTER,
                    GLES20.GL_NEAREST);
            GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_WRAP_S,
                    GLES20.GL_CLAMP_TO_EDGE);
            GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_WRAP_T,
                    GLES20.GL_CLAMP_TO_EDGE);
            int[] r = new int[1];
            GLES20.glGenRenderbuffers(1, r, 0);
            shadowColor = r[0];
            GLES20.glBindRenderbuffer(GLES20.GL_RENDERBUFFER, shadowColor);
            // 0x81A5 is GL_DEPTH_COMPONENT16.
            GLES20.glRenderbufferStorage(GLES20.GL_RENDERBUFFER, 0x81A5, SHADOW_SIZE,
                    SHADOW_SIZE);
            int[] f = new int[1];
            GLES20.glGenFramebuffers(1, f, 0);
            shadowFbo = f[0];
            GLES20.glBindFramebuffer(GLES20.GL_FRAMEBUFFER, shadowFbo);
            GLES20.glFramebufferTexture2D(GLES20.GL_FRAMEBUFFER, GLES20.GL_COLOR_ATTACHMENT0,
                    GLES20.GL_TEXTURE_2D, shadowTex, 0);
            GLES20.glFramebufferRenderbuffer(GLES20.GL_FRAMEBUFFER, GLES20.GL_DEPTH_ATTACHMENT,
                    GLES20.GL_RENDERBUFFER, shadowColor);
            int st = GLES20.glCheckFramebufferStatus(GLES20.GL_FRAMEBUFFER);
            GLES20.glBindFramebuffer(GLES20.GL_FRAMEBUFFER, 0);
            GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, 0);
            SceneLog.line("renderer: shadow map " + SHADOW_SIZE + " rgba status " + st);
            return st == GLES20.GL_FRAMEBUFFER_COMPLETE;
        }

        /** Draw the room from the sun, packing depth into colour. */
        private void renderShadowMap(float sunX, float sunY, float sunZ) {
            float cx = scene.lookX, cy = 0.9f, cz = scene.lookZ;
            Matrix.setLookAtM(lightView, 0,
                    cx + sunX * 14f, cy + sunY * 14f, cz + sunZ * 14f,
                    cx, cy, cz, 0f, 1f, 0f);
            Matrix.orthoM(lightProj, 0, -6f, 6f, -5f, 5f, 1f, 34f);
            Matrix.multiplyMM(lightVp, 0, lightProj, 0, lightView, 0);
            GLES20.glActiveTexture(GLES20.GL_TEXTURE1);
            GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, 0);
            GLES20.glActiveTexture(GLES20.GL_TEXTURE0);
            GLES20.glBindFramebuffer(GLES20.GL_FRAMEBUFFER, shadowFbo);
            GLES20.glViewport(0, 0, SHADOW_SIZE, SHADOW_SIZE);
            // White is depth 1.0 once unpacked: an empty map then means "nothing
            // is nearer than you are", which is what an empty map should mean.
            // The viewport's own clear colour made it mean the opposite.
            GLES20.glClearColor(1f, 1f, 1f, 1f);
            GLES20.glClear(GLES20.GL_COLOR_BUFFER_BIT | GLES20.GL_DEPTH_BUFFER_BIT);
            GLES20.glUseProgram(depthProg);
            for (int i = 0; i < scene.objects.size(); i++) {
                Scene.Obj o = scene.objects.get(i);
                Matrix.setIdentityM(model, 0);
                Matrix.translateM(model, 0, o.x, o.y, o.z);
                Matrix.rotateM(model, 0, o.yaw * 57.29578f, 0f, 1f, 0f);
                Matrix.scaleM(model, 0, o.scale, o.scale, o.scale);
                Matrix.multiplyMM(mvp, 0, lightVp, 0, model, 0);
                GLES20.glUniformMatrix4fv(dMvp, 1, false, mvp, 0);
                mesh(o.mesh).drawPositions(dPos);
            }
            GLES20.glUseProgram(prog);
            if (!shadowPassLogged) {
                shadowPassLogged = true;
                // Read four texels of the map back and say what is in them: the
                // difference between an empty map and a full one is invisible in
                // the final frame, and that is what cost two builds.
                java.nio.ByteBuffer one = java.nio.ByteBuffer.allocateDirect(4);
                int[] at = {256, 256, 100, 400, 400, 100};
                String seen = "";
                for (int i = 0; i < at.length; i += 2) {
                    one.position(0);
                    GLES20.glReadPixels(at[i], at[i + 1], 1, 1, GLES20.GL_RGBA,
                            GLES20.GL_UNSIGNED_BYTE, one);
                    seen = seen + " (" + (one.get(0) & 255) + "," + (one.get(1) & 255)
                            + "," + (one.get(2) & 255) + "," + (one.get(3) & 255) + ")";
                }
                SceneLog.line("renderer: shadow texels" + seen + " error "
                        + GLES20.glGetError() + " objects " + scene.objects.size());
            }
            GLES20.glBindFramebuffer(GLES20.GL_FRAMEBUFFER, 0);
            GLES20.glViewport(0, 0, surfW, surfH);
        }

        /**
         * One soft additive disc of lamp light, flat or stood up on the wall. */
        private void glow(float x, float y, float z, float rad, float tiltDeg) {
            Matrix.setIdentityM(model, 0);
            Matrix.translateM(model, 0, x, y, z);
            if (tiltDeg != 0f) {
                Matrix.rotateM(model, 0, tiltDeg, 1f, 0f, 0f);
            }
            Matrix.scaleM(model, 0, rad, 1f, rad);
            Matrix.multiplyMM(mvp, 0, vp, 0, model, 0);
            GLES20.glUniformMatrix4fv(uMvp, 1, false, mvp, 0);
            GLES20.glUniformMatrix4fv(uModel, 1, false, model, 0);
            GLES20.glUniform3f(uCenter, x, y, z);
            GLES20.glUniform1f(uRadius, rad);
            mesh(Meshes.SHADOW).draw(aPos, aNrm);
        }

        @Override
        public void onDrawFrame(GL10 unused) {
            long now = System.currentTimeMillis();
            if (windowStart == 0) {
                windowStart = now;
            }
            frames++;
            if (now - windowStart >= 2000) {
                SceneLog.line("renderer: " + (frames * 1000L / (now - windowStart))
                        + " fps over " + (now - windowStart) + " ms");
                frames = 0;
                windowStart = now;
            }
            lastFrameMs = now;

            uploadPendingTexture();
            GLES20.glClearColor(0.949f, 0.922f, 0.875f, 1f);
            GLES20.glClear(GLES20.GL_COLOR_BUFFER_BIT | GLES20.GL_DEPTH_BUFFER_BIT);
            GLES20.glUseProgram(prog);

            float cx = (float) (Math.cos(scene.camYaw) * Math.cos(scene.camPitch)) * scene.camDist;
            float cy = (float) Math.sin(scene.camPitch) * scene.camDist;
            float cz = (float) (Math.sin(scene.camYaw) * Math.cos(scene.camPitch)) * scene.camDist;
            Matrix.setLookAtM(viewM, 0, cx + scene.lookX, cy + scene.lookY, cz + scene.lookZ,
                    scene.lookX, scene.lookY, scene.lookZ, 0f, 1f, 0f);
            Matrix.multiplyMM(vp, 0, proj, 0, viewM, 0);

            GLES20.glUniform3f(uSun, 0.72f, 0.42f, 0.55f);
            GLES20.glUniform3f(uEye, cx + scene.lookX, cy + scene.lookY, cz + scene.lookZ);
            GLES20.glUniform3f(uBg, 0.949f, 0.922f, 0.875f);
            GLES20.glUniform3f(uSky, 0.62f, 0.66f, 0.72f);
            GLES20.glUniform3f(uGround, 0.42f, 0.38f, 0.33f);
            GLES20.glUniform1f(uShadow, 0f);
            GLES20.glUniform1f(uGlow, 0f);
            GLES20.glUniform1i(uShadowMap, 1);
            GLES20.glUniform1i(uTex, 0);
            if (shadowsOn) {
                renderShadowMap(0.72f, 0.42f, 0.55f);
                GLES20.glActiveTexture(GLES20.GL_TEXTURE1);
                GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, shadowTex);
                GLES20.glActiveTexture(GLES20.GL_TEXTURE0);
                GLES20.glUniformMatrix4fv(uLightMvp, 1, false, lightVp, 0);
            }
            // After the depth pass, which switches shadows off for itself.
            GLES20.glUniform1f(uShadowsOn, shadowsOn ? 1f : 0f);

            // The floor, faded at its far edge so the room stands on something
            // that has no visible end.
            Matrix.setIdentityM(model, 0);
            Matrix.multiplyMM(mvp, 0, vp, 0, model, 0);
            GLES20.glUniformMatrix4fv(uMvp, 1, false, mvp, 0);
            GLES20.glUniformMatrix4fv(uModel, 1, false, model, 0);
            GLES20.glUniform3f(uColor, 0.560f, 0.490f, 0.420f);
            useTexture(floorTex != 0 ? floorTex : texWood, 1, 0.42f);
            GLES20.glUniform1f(uFade, 1f);
            mesh(Meshes.FLOOR).draw(aPos, aNrm);

            // The grid, on the floor rather than in the air.
            useTexture(0, 0, 0f);
            GLES20.glUniform3f(uColor, 0.430f, 0.330f, 0.235f);
            GLES20.glUniform1f(uFade, 1f);
            grid.draw(aPos, aNrm);
            GLES20.glUniform1f(uFade, 0f);

            // Contact shadows, blended onto the floor.
            GLES20.glEnable(GLES20.GL_BLEND);
            GLES20.glBlendFunc(GLES20.GL_SRC_ALPHA, GLES20.GL_ONE_MINUS_SRC_ALPHA);
            GLES20.glDepthMask(false);
            GLES20.glUniform1f(uShadow, 1f);
            for (int i = 0; i < scene.objects.size(); i++) {
                Scene.Obj o = scene.objects.get(i);
                Meshes mm = Meshes.get(o.mesh);
                float foot = Math.max(mm.maxX - mm.minX, mm.maxZ - mm.minZ) * 0.5f * o.scale;
                if (foot <= 0f || !o.focus) {
                    continue;
                }
                float rad = foot * 0.85f;
                Matrix.setIdentityM(model, 0);
                Matrix.translateM(model, 0, o.x, 0.004f, o.z);
                Matrix.scaleM(model, 0, rad, 1f, rad);
                Matrix.multiplyMM(mvp, 0, vp, 0, model, 0);
                GLES20.glUniformMatrix4fv(uMvp, 1, false, mvp, 0);
                GLES20.glUniformMatrix4fv(uModel, 1, false, model, 0);
                GLES20.glUniform3f(uCenter, o.x, 0f, o.z);
                GLES20.glUniform1f(uRadius, rad);
                mesh(Meshes.SHADOW).draw(aPos, aNrm);
            }
            GLES20.glUniform1f(uShadow, 0f);
            // The lamp's light: a warm pool on the floor and a soft glow on the
            // wall behind it. Additive, so it brightens the room rather than
            // painting a disc over it. Without this the lamp is a white cone
            // that lights nothing.
            if (scene.glowRadius > 0f) {
                GLES20.glBlendFunc(GLES20.GL_SRC_ALPHA, GLES20.GL_ONE);
                GLES20.glUniform1f(uGlow, 1f);
                glow(scene.lampX, 0.008f, scene.lampZ, scene.glowRadius, 0f);
                glow(scene.lampX, 1.15f, scene.wallZ + 0.10f, scene.glowRadius * 0.95f, 90f);
                GLES20.glUniform1f(uGlow, 0f);
            }
            GLES20.glDepthMask(true);
            GLES20.glDisable(GLES20.GL_BLEND);

            for (int i = 0; i < scene.objects.size(); i++) {
                Scene.Obj o = scene.objects.get(i);
                Mesh m = mesh(o.mesh);
                Matrix.setIdentityM(model, 0);
                Matrix.translateM(model, 0, o.x, o.y, o.z);
                Matrix.rotateM(model, 0, o.yaw * 57.29578f, 0f, 1f, 0f);
                Matrix.scaleM(model, 0, o.scale, o.scale, o.scale);
                Matrix.multiplyMM(mvp, 0, vp, 0, model, 0);
                GLES20.glUniformMatrix4fv(uMvp, 1, false, mvp, 0);
                GLES20.glUniformMatrix4fv(uModel, 1, false, model, 0);
                if (o.mesh == Meshes.WALL) {
                    useTexture(texPlaster, 2, 0.55f);
                } else {
                    useTexture(0, 0, 0f);
                }
                GLES20.glUniform3f(uColor, o.r, o.g, o.b);
                m.draw(aPos, aNrm);
            }

            if (grab) {
                android.graphics.Bitmap frame = readBack(surfW, surfH);
                if (frame != null && view.sink != null) {
                    view.post(new Deliver(view.sink, frame));
                }
            }
        }

        /**
         * The frame as it was drawn, read straight out of GL.
         *
         * The emulator's screencap comes back black at this display size, so
         * the only dependable picture of the viewport is the one the renderer
         * reads out of its own framebuffer. Rows come back bottom-up.
         */
        private android.graphics.Bitmap readBack(int w, int h) {
            if (w <= 0 || h <= 0) {
                return null;
            }
            java.nio.ByteBuffer buf = java.nio.ByteBuffer.allocateDirect(w * h * 4);
            buf.order(java.nio.ByteOrder.nativeOrder());
            GLES20.glReadPixels(0, 0, w, h, GLES20.GL_RGBA, GLES20.GL_UNSIGNED_BYTE, buf);
            int err = GLES20.glGetError();
            if (err != 0) {
                SceneLog.line("renderer: read-back error 0x" + Integer.toHexString(err));
            }
            int[] px = new int[w * h];
            byte[] row = new byte[w * 4];
            for (int y = 0; y < h; y++) {
                buf.position((h - 1 - y) * w * 4);
                buf.get(row);
                int base = y * w;
                for (int x = 0; x < w; x++) {
                    int r = row[x * 4] & 0xff;
                    int g = row[x * 4 + 1] & 0xff;
                    int b = row[x * 4 + 2] & 0xff;
                    px[base + x] = 0xff000000 | (r << 16) | (g << 8) | b;
                }
            }
            android.graphics.Bitmap bmp = android.graphics.Bitmap.createBitmap(
                    w, h, android.graphics.Bitmap.Config.ARGB_8888);
            bmp.setPixels(px, 0, w, 0, 0, w, h);
            return bmp;
        }

        private Mesh mesh(int id) {
            Integer key = Integer.valueOf(id);
            Mesh m = meshes.get(key);
            if (m == null) {
                Meshes src = Meshes.get(id);
                m = new Mesh(src.verts, src.idx);
                meshes.put(key, m);
            }
            return m;
        }

        // The grid sat at y = 0, exactly on the floor's top face, so the two
        // fought for the depth buffer and the floor came back striped. Four
        // thousandths of a unit is enough to separate them.
        private static final float GRID_Y = 0.004f;

        /** A 16x16 grid on the floor, two triangles a cell. */
        private static float[] gridVerts() {
            // Twelve cells over twelve units: a smaller floor keeps the far
            // edge inside the frame, where a line is still a line.
            int n = 7;
            float half = 3.5f;
            float step = half * 2f / n;
            // Two lines an iteration, six vertices a line, six floats a vertex:
            // the first version sized this for one line an iteration and the
            // render thread died on the first frame with index 816 of 816.
            float[] out = new float[(n + 1) * 2 * 6 * 6];
            int k = 0;
            for (int i = 0; i <= n; i++) {
                float p = -half + i * step;
                // A line along z at x = p.
                k = line(out, k, p, -half, p, half);
                // A line along x at z = p.
                k = line(out, k, -half, p, half, p);
            }
            return out;
        }

        private static int line(float[] out, int k, float x0, float z0, float x1, float z1) {
            // 0.012 of a unit was under a pixel at this camera and the grid
            // came back as a field of dots. A line has to be a line.
            float w = 0.035f;
            float[][] quad = {
                {x0 - w, GRID_Y, z0}, {x0 + w, GRID_Y, z0},
                {x1 + w, GRID_Y, z1}, {x1 - w, GRID_Y, z1},
            };
            int[] order = {0, 1, 2, 0, 2, 3};
            for (int i = 0; i < 6; i++) {
                float[] p = quad[order[i]];
                out[k++] = p[0];
                out[k++] = p[1];
                out[k++] = p[2];
                out[k++] = 0f;
                out[k++] = 1f;
                out[k++] = 0f;
            }
            return k;
        }

        private static int build(String vs, String fs) {
            int v = shader(GLES20.GL_VERTEX_SHADER, vs);
            int f = shader(GLES20.GL_FRAGMENT_SHADER, fs);
            int p = GLES20.glCreateProgram();
            GLES20.glAttachShader(p, v);
            GLES20.glAttachShader(p, f);
            GLES20.glLinkProgram(p);
            int[] ok = new int[1];
            GLES20.glGetProgramiv(p, GLES20.GL_LINK_STATUS, ok, 0);
            if (ok[0] == 0) {
                SceneLog.line("renderer: link failed " + GLES20.glGetProgramInfoLog(p));
            }
            return p;
        }

        private static int shader(int type, String src) {
            int s = GLES20.glCreateShader(type);
            GLES20.glShaderSource(s, src);
            GLES20.glCompileShader(s);
            int[] ok = new int[1];
            GLES20.glGetShaderiv(s, GLES20.GL_COMPILE_STATUS, ok, 0);
            if (ok[0] == 0) {
                SceneLog.line("renderer: compile failed " + GLES20.glGetShaderInfoLog(s));
            }
            return s;
        }
    }

    /** One uploaded mesh: a vertex buffer and an index buffer. */
    static class Mesh {
        private final FloatBuffer verts;
        private final ShortBuffer idx;
        private final int count;

        Mesh(float[] v) {
            verts = ByteBuffer.allocateDirect(v.length * 4)
                    .order(ByteOrder.nativeOrder()).asFloatBuffer();
            verts.put(v).position(0);
            idx = null;
            count = v.length / 6;
        }

        Mesh(float[] v, short[] i) {
            verts = ByteBuffer.allocateDirect(v.length * 4)
                    .order(ByteOrder.nativeOrder()).asFloatBuffer();
            verts.put(v).position(0);
            idx = ByteBuffer.allocateDirect(i.length * 2)
                    .order(ByteOrder.nativeOrder()).asShortBuffer();
            idx.put(i).position(0);
            count = i.length;
        }

        /** Positions only: the depth pass has no use for a normal. */
        void drawPositions(int aPos) {
            GLES20.glEnableVertexAttribArray(aPos);
            GLES20.glVertexAttribPointer(aPos, 3, GLES20.GL_FLOAT, false, 24, verts);
            if (idx != null) {
                GLES20.glDrawElements(GLES20.GL_TRIANGLES, count, GLES20.GL_UNSIGNED_SHORT, idx);
            } else {
                GLES20.glDrawArrays(GLES20.GL_TRIANGLES, 0, count);
            }
            GLES20.glDisableVertexAttribArray(aPos);
        }

        void draw(int aPos, int aNrm) {
            GLES20.glEnableVertexAttribArray(aPos);
            GLES20.glVertexAttribPointer(aPos, 3, GLES20.GL_FLOAT, false, 24, verts);
            GLES20.glEnableVertexAttribArray(aNrm);
            verts.position(3);
            GLES20.glVertexAttribPointer(aNrm, 3, GLES20.GL_FLOAT, false, 24, verts);
            verts.position(0);
            if (idx != null) {
                GLES20.glDrawElements(GLES20.GL_TRIANGLES, count, GLES20.GL_UNSIGNED_SHORT, idx);
            } else {
                GLES20.glDrawArrays(GLES20.GL_TRIANGLES, 0, count);
            }
            GLES20.glDisableVertexAttribArray(aPos);
            GLES20.glDisableVertexAttribArray(aNrm);
        }
    }
}
