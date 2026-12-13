package com.mostafa.scenestudiorust;

/**
 * The meshes the editor draws, built once as triangle soups.
 *
 * A mesh is a float array of positions and normals, six a vertex, and a short
 * array of indices. Everything is built from boxes, cylinders and cones, so a
 * table is a top and four legs rather than a model file.
 */
public class Meshes {
    public static final int CUBE = 0;
    public static final int TABLE = 1;
    public static final int CHAIR = 2;
    public static final int LAMP = 3;
    public static final int SPHERE = 4;
    /** The floor, and the flat disc a contact shadow is drawn with. */
    public static final int FLOOR = 5;
    public static final int SHADOW = 6;
    /** Scenery: a rug and two walls, so the room is a room. */
    public static final int RUG = 7;
    public static final int WALL = 8;
    public static final int SIDEWALL = 9;

    /** Positions and normals, six floats a vertex. */
    public final float[] verts;
    /** Triangle indices. */
    public final short[] idx;
    /** The box this mesh occupies, so a camera can frame it without guessing. */
    public final float minX, minY, minZ, maxX, maxY, maxZ;

    private Meshes(float[] v, short[] i) {
        this.verts = v;
        this.idx = i;
        float lo = Float.MAX_VALUE, hi = -Float.MAX_VALUE;
        float lx = lo, ly = lo, lz = lo, hx = hi, hy = hi, hz = hi;
        for (int k = 0; k + 5 < v.length; k += 6) {
            lx = Math.min(lx, v[k]);
            hx = Math.max(hx, v[k]);
            ly = Math.min(ly, v[k + 1]);
            hy = Math.max(hy, v[k + 1]);
            lz = Math.min(lz, v[k + 2]);
            hz = Math.max(hz, v[k + 2]);
        }
        minX = lx;
        maxX = hx;
        minY = ly;
        maxY = hy;
        minZ = lz;
        maxZ = hz;
    }

    private static final java.util.Map<Integer, Meshes> CACHE =
            new java.util.HashMap<Integer, Meshes>();

    public static synchronized Meshes get(int id) {
        Integer key = Integer.valueOf(id);
        Meshes m = CACHE.get(key);
        if (m == null) {
            m = build(id);
            CACHE.put(key, m);
        }
        return m;
    }

    private static Meshes build(int id) {
        Builder b = new Builder();
        if (id == CUBE) {
            b.box(0f, 0f, 0f, 1f, 1f, 1f);
        } else if (id == TABLE) {
            b.box(0f, 0.70f, 0f, 1.6f, 0.10f, 0.9f);
            b.box(-0.70f, 0.35f, -0.35f, 0.10f, 0.70f, 0.10f);
            b.box(0.70f, 0.35f, -0.35f, 0.10f, 0.70f, 0.10f);
            b.box(-0.70f, 0.35f, 0.35f, 0.10f, 0.70f, 0.10f);
            b.box(0.70f, 0.35f, 0.35f, 0.10f, 0.70f, 0.10f);
        } else if (id == CHAIR) {
            b.box(0f, 0.45f, 0f, 0.55f, 0.08f, 0.55f);
            b.box(0f, 0.75f, -0.24f, 0.55f, 0.60f, 0.08f);
            b.box(-0.22f, 0.22f, -0.22f, 0.07f, 0.45f, 0.07f);
            b.box(0.22f, 0.22f, -0.22f, 0.07f, 0.45f, 0.07f);
            b.box(-0.22f, 0.22f, 0.22f, 0.07f, 0.45f, 0.07f);
            b.box(0.22f, 0.22f, 0.22f, 0.07f, 0.45f, 0.07f);
        } else if (id == LAMP) {
            // A floor lamp has to read as a lamp from across a viewport: a
            // 0.035 pole is a hairline at this distance.
            // A cylinder runs from its y up by its height, not around it: the
            // pole was starting at 0.85 and ending past the shade, which is
            // why the lamp read as a ring with a floating shade.
            // A shade, not a spike: wide at the bottom, narrower at the top.
            b.cylinder(0f, 0f, 0f, 0.36f, 0.05f, 16);
            b.cylinder(0f, 0.05f, 0f, 0.055f, 1.62f, 12);
            b.frustum(0f, 1.62f, 0f, 0.46f, 0.22f, 0.44f, 18);
            b.cylinder(0f, 2.06f, 0f, 0.20f, 0.03f, 16);
        } else if (id == FLOOR) {
            // One large plane, so the room stands on something instead of on
            // nothing. It is drawn first and faded out at its far edge.
            b.box(0f, -0.01f, 0f, 44f, 0.02f, 44f);
        } else if (id == SHADOW) {
            b.disc(0f, 0f, 0f, 1f, 28);
        } else if (id == RUG) {
            b.box(0f, 0.012f, 0f, 3.0f, 0.024f, 2.1f);
        } else if (id == WALL) {
            b.box(0f, 1.5f, 0f, 7.5f, 3.0f, 0.14f);
        } else if (id == SIDEWALL) {
            b.box(0f, 1.5f, 0f, 0.14f, 3.0f, 5.4f);
        } else {
            b.sphere(0f, 0f, 0f, 0.6f, 18, 12);
        }
        return new Meshes(b.verts(), b.indices());
    }

    /** A triangle soup builder: positions, normals, indices. */
    private static class Builder {
        private float[] v = new float[6 * 256];
        private short[] i = new short[256];
        private int vn = 0, in = 0;

        private void vert(float x, float y, float z, float nx, float ny, float nz) {
            if (vn * 6 + 6 > v.length) {
                float[] n = new float[v.length * 2];
                System.arraycopy(v, 0, n, 0, v.length);
                v = n;
            }
            v[vn * 6] = x;
            v[vn * 6 + 1] = y;
            v[vn * 6 + 2] = z;
            v[vn * 6 + 3] = nx;
            v[vn * 6 + 4] = ny;
            v[vn * 6 + 5] = nz;
            vn++;
        }

        private void tri(int a, int b, int c) {
            if (in + 3 > i.length) {
                short[] n = new short[i.length * 2];
                System.arraycopy(i, 0, n, 0, i.length);
                i = n;
            }
            i[in++] = (short) a;
            i[in++] = (short) b;
            i[in++] = (short) c;
        }

        /** A box from its centre and its full size, one quad a face. */
        void box(float cx, float cy, float cz, float sx, float sy, float sz) {
            float hx = sx * 0.5f, hy = sy * 0.5f, hz = sz * 0.5f;
            face(cx, cy, cz, hx, hy, hz, 0);
            face(cx, cy, cz, hx, hy, hz, 1);
            face(cx, cy, cz, hx, hy, hz, 2);
        }

        private void face(float cx, float cy, float cz, float hx, float hy, float hz, int axis) {
            int base = vn;
            if (axis == 0) {
                vert(cx - hx, cy - hy, cz - hz, -1, 0, 0);
                vert(cx - hx, cy - hy, cz + hz, -1, 0, 0);
                vert(cx - hx, cy + hy, cz + hz, -1, 0, 0);
                vert(cx - hx, cy + hy, cz - hz, -1, 0, 0);
                vert(cx + hx, cy - hy, cz - hz, 1, 0, 0);
                vert(cx + hx, cy - hy, cz + hz, 1, 0, 0);
                vert(cx + hx, cy + hy, cz + hz, 1, 0, 0);
                vert(cx + hx, cy + hy, cz - hz, 1, 0, 0);
            } else if (axis == 1) {
                vert(cx - hx, cy - hy, cz - hz, 0, -1, 0);
                vert(cx + hx, cy - hy, cz - hz, 0, -1, 0);
                vert(cx + hx, cy - hy, cz + hz, 0, -1, 0);
                vert(cx - hx, cy - hy, cz + hz, 0, -1, 0);
                vert(cx - hx, cy + hy, cz - hz, 0, 1, 0);
                vert(cx + hx, cy + hy, cz - hz, 0, 1, 0);
                vert(cx + hx, cy + hy, cz + hz, 0, 1, 0);
                vert(cx - hx, cy + hy, cz + hz, 0, 1, 0);
            } else {
                vert(cx - hx, cy - hy, cz - hz, 0, 0, -1);
                vert(cx + hx, cy - hy, cz - hz, 0, 0, -1);
                vert(cx + hx, cy + hy, cz - hz, 0, 0, -1);
                vert(cx - hx, cy + hy, cz - hz, 0, 0, -1);
                vert(cx - hx, cy - hy, cz + hz, 0, 0, 1);
                vert(cx + hx, cy - hy, cz + hz, 0, 0, 1);
                vert(cx + hx, cy + hy, cz + hz, 0, 0, 1);
                vert(cx - hx, cy + hy, cz + hz, 0, 0, 1);
            }
            // Six quads: two caps and four sides, in the winding that faces out.
            for (int k = 0; k < 2; k++) {
                int o = base + k * 4;
                tri(o, o + 1, o + 2);
                tri(o, o + 2, o + 3);
            }
            // The four sides are drawn from the two cap quads' corners, so a
            // box is two flat quads plus the sides between them.
            int a0 = base, b0 = base + 4;
            quad(a0, a0 + 1, b0 + 1, b0);
            quad(a0 + 1, a0 + 2, b0 + 2, b0 + 1);
            quad(a0 + 2, a0 + 3, b0 + 3, b0 + 2);
            quad(a0 + 3, a0, b0, b0 + 3);
        }

        private void quad(int a, int b, int c, int d) {
            tri(a, b, c);
            tri(a, c, d);
        }

        void cylinder(float cx, float cy, float cz, float radius, float height, int seg) {
            int base = vn;
            for (int i = 0; i <= seg; i++) {
                float a = (float) (i * 2.0 * Math.PI / seg);
                float nx = (float) Math.cos(a), nz = (float) Math.sin(a);
                vert(cx + nx * radius, cy, cz + nz * radius, nx, 0, nz);
                vert(cx + nx * radius, cy + height, cz + nz * radius, nx, 0, nz);
            }
            for (int i = 0; i < seg; i++) {
                int o = base + i * 2;
                quad(o, o + 2, o + 3, o + 1);
            }
        }

        void frustum(float cx, float cy, float cz, float rBottom, float rTop,
                float height, int seg) {
            int base = vn;
            for (int i = 0; i <= seg; i++) {
                float a = (float) (i * 2.0 * Math.PI / seg);
                float nx = (float) Math.cos(a), nz = (float) Math.sin(a);
                float ny = (rBottom - rTop) / Math.max(height, 0.0001f);
                vert(cx + nx * rBottom, cy, cz + nz * rBottom, nx, ny, nz);
                vert(cx + nx * rTop, cy + height, cz + nz * rTop, nx, ny, nz);
            }
            for (int i = 0; i < seg; i++) {
                int o = base + i * 2;
                quad(o, o + 2, o + 3, o + 1);
            }
        }

        /** A flat disc in the ground plane, radius 1, facing up. */
        void disc(float cx, float cy, float cz, float radius, int seg) {
            int centre = vn;
            vert(cx, cy, cz, 0f, 1f, 0f);
            for (int i = 0; i <= seg; i++) {
                float a = (float) (i * 2.0 * Math.PI / seg);
                vert(cx + (float) Math.cos(a) * radius, cy,
                        cz + (float) Math.sin(a) * radius, 0f, 1f, 0f);
            }
            for (int i = 0; i < seg; i++) {
                tri(centre, centre + 1 + i, centre + 2 + i);
            }
        }

        void cone(float cx, float cy, float cz, float radius, float height, int seg) {
            int base = vn;
            for (int i = 0; i <= seg; i++) {
                float a = (float) (i * 2.0 * Math.PI / seg);
                float nx = (float) Math.cos(a), nz = (float) Math.sin(a);
                vert(cx + nx * radius, cy, cz + nz * radius, nx, 0.7f, nz);
                vert(cx, cy + height, cz, nx, 0.7f, nz);
            }
            for (int i = 0; i < seg; i++) {
                int o = base + i * 2;
                tri(o, o + 2, o + 1);
            }
        }

        void sphere(float cx, float cy, float cz, float radius, int seg, int rings) {
            int base = vn;
            for (int y = 0; y <= rings; y++) {
                float v = (float) y / rings;
                float phi = (float) (v * Math.PI);
                for (int x = 0; x <= seg; x++) {
                    float u = (float) x / seg;
                    float theta = (float) (u * 2.0 * Math.PI);
                    float nx = (float) (Math.sin(phi) * Math.cos(theta));
                    float ny = (float) Math.cos(phi);
                    float nz = (float) (Math.sin(phi) * Math.sin(theta));
                    vert(cx + nx * radius, cy + ny * radius, cz + nz * radius, nx, ny, nz);
                }
            }
            for (int y = 0; y < rings; y++) {
                for (int x = 0; x < seg; x++) {
                    int a = base + y * (seg + 1) + x;
                    int b = a + seg + 1;
                    quad(a, b, b + 1, a + 1);
                }
            }
        }

        float[] verts() {
            float[] out = new float[vn * 6];
            System.arraycopy(v, 0, out, 0, out.length);
            return out;
        }

        short[] indices() {
            short[] out = new short[in];
            System.arraycopy(i, 0, out, 0, out.length);
            return out;
        }
    }
}
