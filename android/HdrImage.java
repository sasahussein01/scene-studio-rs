package com.mostafa.scenestudiorust;

/**
 * A Radiance .hdr file, decoded to linear RGB floats.
 *
 * Filament's own HDRLoader lives in filament-utils as Kotlin, which would drag
 * the Kotlin runtime into the APK for one function, so this does the decode.
 * The format is a short ASCII header, then either a flat run of RGBE bytes or
 * new style run length encoding, one scanline at a time, one channel at a time.
 */
public final class HdrImage {

    public int width;
    public int height;
    /** width*height*3 linear floats, row zero at the top. */
    public float[] rgb;

    /** Decode, and optionally average 2x2 blocks to quarter the pixel count. */
    public static HdrImage decode(byte[] src, boolean halve) throws Exception {
        int p = 0;
        while (true) {
            int e = lineEnd(src, p);
            String line = new String(src, p, e - p, "ISO-8859-1").trim();
            p = e + 1;
            if (line.length() == 0) {
                break;
            }
            if (line.startsWith("FORMAT=") && line.indexOf("32-bit_rle_rgbe") < 0) {
                throw new Exception("hdr: unsupported " + line);
            }
        }
        int e = lineEnd(src, p);
        String[] tok = new String(src, p, e - p, "ISO-8859-1").trim().split("\\s+");
        p = e + 1;
        // The common orientation, and the only one Poly Haven writes.
        if (tok.length < 4 || !tok[0].equals("-Y") || !tok[2].equals("+X")) {
            throw new Exception("hdr: orientation " + tok[0] + " " + tok[2]);
        }
        int h = Integer.parseInt(tok[1]);
        int w = Integer.parseInt(tok[3]);

        int ow = halve ? Math.max(1, w / 2) : w;
        int oh = halve ? Math.max(1, h / 2) : h;
        HdrImage img = new HdrImage();
        img.width = ow;
        img.height = oh;
        img.rgb = new float[ow * oh * 3];

        byte[] scan = new byte[w * 4];
        for (int y = 0; y < h; y++) {
            boolean rle = p + 3 < src.length && (src[p] & 0xff) == 2 && (src[p + 1] & 0xff) == 2
                    && (((src[p + 2] & 0xff) << 8) | (src[p + 3] & 0xff)) == w;
            if (rle) {
                p += 4;
                for (int c = 0; c < 4; c++) {
                    int x = 0;
                    while (x < w) {
                        int n = src[p] & 0xff;
                        p++;
                        if (n > 128) {
                            n -= 128;
                            byte v = src[p];
                            p++;
                            for (int k = 0; k < n; k++) {
                                scan[(x + k) * 4 + c] = v;
                            }
                            x += n;
                        } else {
                            for (int k = 0; k < n; k++) {
                                scan[(x + k) * 4 + c] = src[p];
                                p++;
                            }
                            x += n;
                        }
                    }
                }
            } else {
                System.arraycopy(src, p, scan, 0, w * 4);
                p += w * 4;
            }
            int row = y / (halve ? 2 : 1);
            if (row >= oh) {
                continue;
            }
            for (int x = 0; x < w; x++) {
                int col = x / (halve ? 2 : 1);
                if (col >= ow) {
                    continue;
                }
                int base = (row * ow + col) * 3;
                int s = x * 4;
                int ex = scan[s + 3] & 0xff;
                if (ex == 0) {
                    continue;
                }
                float f = (float) Math.pow(2.0, ex - 136);
                img.rgb[base] += (scan[s] & 0xff) * f;
                img.rgb[base + 1] += (scan[s + 1] & 0xff) * f;
                img.rgb[base + 2] += (scan[s + 2] & 0xff) * f;
            }
        }
        if (halve) {
            float k = 0.25f;
            for (int i = 0; i < img.rgb.length; i++) {
                img.rgb[i] *= k;
            }
        }
        return img;
    }

    private static int lineEnd(byte[] s, int from) {
        int i = from;
        while (i < s.length && s[i] != '\n') {
            i++;
        }
        return i;
    }
}
