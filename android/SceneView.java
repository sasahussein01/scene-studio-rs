package com.mostafa.scenestudiorust;

import android.content.Context;
import android.opengl.GLES20;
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
    private final Scene scene;
    private final SceneRenderer renderer;

    public SceneView(Context context, Scene scene) {
        super(context);
        this.scene = scene;
        setEGLContextClientVersion(2);
        renderer = new SceneRenderer(scene);
        setRenderer(renderer);
        setRenderMode(GLSurfaceView.RENDERMODE_WHEN_DIRTY);
    }

    static class SceneRenderer implements GLSurfaceView.Renderer {
        private final Scene scene;
        private int prog;
        private int aPos, aNrm, uMvp, uModel, uColor, uSun, uEye;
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

        SceneRenderer(Scene scene) {
            this.scene = scene;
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

        private static final String FS =
            "precision mediump float;\n"
            + "varying vec3 v_nrm;\n"
            + "varying vec3 v_pos;\n"
            + "uniform vec3 u_color;\n"
            + "uniform vec3 u_sun;\n"
            + "uniform vec3 u_eye;\n"
            + "void main() {\n"
            + "  vec3 n = normalize(v_nrm);\n"
            + "  float d = max(dot(n, u_sun), 0.0);\n"
            + "  vec3 lit = u_color * (0.22 + 0.78 * d);\n"
            + "  vec3 v = normalize(u_eye - v_pos);\n"
            + "  vec3 h = normalize(u_sun + v);\n"
            + "  float s = pow(max(dot(n, h), 0.0), 40.0) * 0.18;\n"
            + "  gl_FragColor = vec4(lit + s, 1.0);\n"
            + "}\n";

        @Override
        public void onSurfaceCreated(GL10 unused, EGLConfig config) {
            GLES20.glClearColor(0.055f, 0.065f, 0.085f, 1f);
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
            meshes.clear();
            grid = new Mesh(gridVerts());
            SceneLog.line("renderer: program " + prog + " attributes " + aPos + "," + aNrm);
        }

        @Override
        public void onSurfaceChanged(GL10 unused, int w, int h) {
            GLES20.glViewport(0, 0, w, h);
            float aspect = h > 0 ? (float) w / (float) h : 1f;
            Matrix.perspectiveM(proj, 0, 45f, aspect, 0.1f, 200f);
            SceneLog.line("renderer: surface " + w + "x" + h);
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

            GLES20.glClear(GLES20.GL_COLOR_BUFFER_BIT | GLES20.GL_DEPTH_BUFFER_BIT);
            GLES20.glUseProgram(prog);

            float cx = (float) (Math.cos(scene.camYaw) * Math.cos(scene.camPitch)) * scene.camDist;
            float cy = (float) Math.sin(scene.camPitch) * scene.camDist;
            float cz = (float) (Math.sin(scene.camYaw) * Math.cos(scene.camPitch)) * scene.camDist;
            Matrix.setLookAtM(viewM, 0, cx, cy + 0.8f, cz, 0f, 0.8f, 0f, 0f, 1f, 0f);
            Matrix.multiplyMM(vp, 0, proj, 0, viewM, 0);

            GLES20.glUniform3f(uSun, 0.45f, 0.78f, 0.42f);
            GLES20.glUniform3f(uEye, cx, cy, cz);

            // The floor: one quad with a grid drawn into its colour.
            Matrix.setIdentityM(model, 0);
            Matrix.multiplyMM(mvp, 0, vp, 0, model, 0);
            GLES20.glUniformMatrix4fv(uMvp, 1, false, mvp, 0);
            GLES20.glUniformMatrix4fv(uModel, 1, false, model, 0);
            GLES20.glUniform3f(uColor, 0.16f, 0.18f, 0.22f);
            grid.draw(aPos, aNrm);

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
                GLES20.glUniform3f(uColor, o.r, o.g, o.b);
                m.draw(aPos, aNrm);
            }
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

        /** A 16x16 grid on the floor, two triangles a cell. */
        private static float[] gridVerts() {
            int n = 16;
            float half = 8f;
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
            float w = 0.012f;
            float[][] quad = {
                {x0 - w, 0f, z0}, {x0 + w, 0f, z0},
                {x1 + w, 0f, z1}, {x1 - w, 0f, z1},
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
