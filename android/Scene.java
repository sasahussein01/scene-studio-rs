package com.mostafa.scenestudiorust;

import java.util.ArrayList;
import java.util.List;

/**
 * The scene, and the only copy of it.
 *
 * The views read this and change it; the renderer draws it. There is no second
 * copy anywhere, because every fault of the last day came from two places
 * disagreeing about one thing.
 */
public class Scene {
    public static final int ACTION_ADD = 1;
    public static final int ACTION_COLOR = 2;
    public static final int ACTION_DELETE = 3;
    public static final int ACTION_RESET = 4;
    public static final int ACTION_EXPORT = 5;

    /** One object: where it stands, what colour, which mesh, how it is turned. */
    public static class Obj {
        public float x, y, z;
        public float r, g, b;
        public int mesh;
        public float yaw;
        public float scale;

        Obj(float x, float y, float z, float r, float g, float b, int mesh, float yaw, float scale) {
            this.x = x;
            this.y = y;
            this.z = z;
            this.r = r;
            this.g = g;
            this.b = b;
            this.mesh = mesh;
            this.yaw = yaw;
            this.scale = scale;
        }
    }

    public final List<Obj> objects = new ArrayList<Obj>();
    /** Camera orbit: yaw, pitch, distance, and the point it looks at. */
    public float camYaw = 0.6f, camPitch = 0.35f, camDist = 6.5f;
    /** The point the camera looks at: the middle of the room, not the origin. */
    public float lookX = 0f, lookY = 0.8f, lookZ = 0f;
    public int nextColor = 0;

    private static final float[][] PALETTE = {
        {0.78f, 0.72f, 0.62f},
        {0.62f, 0.30f, 0.28f},
        {0.30f, 0.42f, 0.58f},
        {0.42f, 0.52f, 0.36f},
        {0.70f, 0.58f, 0.32f},
    };

    /** The room the editor opens with: a table, two chairs and a lamp. */
    public void addDefaultRoom() {
        objects.clear();
        // Every mesh is built standing on y = 0, so an object's y is where its
        // feet are. The furniture was being placed at its own height above the
        // floor, which left the whole room floating over the grid.
        objects.add(new Obj(0f, 0f, 0f, 0.55f, 0.42f, 0.30f, Meshes.TABLE, 0f, 1f));
        objects.add(new Obj(-0.9f, 0f, 0.15f, 0.46f, 0.43f, 0.39f, Meshes.CHAIR, 0.2f, 1f));
        objects.add(new Obj(0.9f, 0f, 0.15f, 0.46f, 0.43f, 0.39f, Meshes.CHAIR, -0.2f, 1f));
        objects.add(new Obj(1.6f, 0f, -0.6f, 0.86f, 0.84f, 0.79f, Meshes.LAMP, 0f, 1f));
    }

    public void apply(int action) {
        if (action == ACTION_ADD) {
            int n = objects.size();
            float angle = n * 1.1f;
            float radius = 1.9f + 0.35f * n;
            float[] c = PALETTE[nextColor % PALETTE.length];
            nextColor++;
            objects.add(new Obj((float) Math.cos(angle) * radius, 0.6f,
                    (float) Math.sin(angle) * radius, c[0], c[1], c[2],
                    Meshes.CUBE, 0f, 1f));
        } else if (action == ACTION_COLOR) {
            if (!objects.isEmpty()) {
                float[] c = PALETTE[nextColor % PALETTE.length];
                nextColor++;
                Obj last = objects.get(objects.size() - 1);
                last.r = c[0];
                last.g = c[1];
                last.b = c[2];
            }
        } else if (action == ACTION_DELETE) {
            if (objects.size() > 1) {
                objects.remove(objects.size() - 1);
            }
        } else if (action == ACTION_RESET) {
            camYaw = 0.6f;
            camPitch = 0.35f;
            camDist = 6.5f;
        }
    }
}
