package com.mostafa.scenestudiorust;

import android.content.Context;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.FileInputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Iterator;

/**
 * Assets fetched on demand and kept on the phone.
 *
 * Nothing is bundled: the APK stays small, and a texture is downloaded the
 * first time it is used and then read from the cache. Every source here is
 * CC0, free, and needs no key or account - Poly Haven's public API.
 */
public final class AssetStore {
    private AssetStore() {
    }

    private static File dir(Context c) {
        File d = new File(c.getFilesDir(), "assets");
        if (!d.exists()) {
            d.mkdirs();
        }
        return d;
    }

    /** A stable file name for a URL, so the cache survives a restart. */
    private static String nameFor(String url) {
        int h = url.hashCode();
        return Integer.toHexString(h) + "-" + url.length();
    }

    public static byte[] get(Context c, String url) throws IOException {
        File f = new File(dir(c), nameFor(url));
        if (f.length() > 0) {
            SceneLog.line("assets: cache " + f.length() + " bytes " + url);
            return readFile(f);
        }
        HttpURLConnection conn = (HttpURLConnection) new URL(url).openConnection();
        conn.setConnectTimeout(15000);
        conn.setReadTimeout(30000);
        conn.setRequestProperty("User-Agent", "SceneStudioRS/1.0 (CC0 assets)");
        int code = conn.getResponseCode();
        if (code != 200) {
            SceneLog.line("assets: http " + code + " " + url);
            throw new IOException("http " + code + " for " + url);
        }
        byte[] body = readStream(conn.getInputStream());
        FileOutputStream out = new FileOutputStream(f);
        out.write(body);
        out.close();
        conn.disconnect();
        SceneLog.line("assets: fetched " + body.length + " bytes " + url);
        return body;
    }

    /**
     * A wood texture from Poly Haven's texture library.
     *
     * Sorted and taken from the front so a run is reproducible: the same
     * build asks for the same asset every time, which is what makes a frame
     * comparable to the last one.
     */
    public static String pickWoodTexture(Context c) throws Exception {
        String json = new String(get(c,
                "https://api.polyhaven.com/assets?t=textures&categories=wood"), "UTF-8");
        org.json.JSONObject all = new org.json.JSONObject(json);
        ArrayList<String> ids = new ArrayList<String>();
        Iterator<String> it = all.keys();
        while (it.hasNext()) {
            ids.add(it.next());
        }
        Collections.sort(ids);
        SceneLog.line("assets: wood textures " + ids.size());
        if (ids.isEmpty()) {
            return null;
        }
        return ids.get(0);
    }

    /** The 1k jpg diffuse of a Poly Haven asset: about 600KB, not 10MB. */
    public static String diffuseUrl(Context c, String id) throws Exception {
        String json = new String(get(c, "https://api.polyhaven.com/files/" + id), "UTF-8");
        org.json.JSONObject files = new org.json.JSONObject(json);
        org.json.JSONObject one = files.getJSONObject("Diffuse").getJSONObject("1k")
                .getJSONObject("jpg");
        return one.getString("url");
    }

    /** A glTF and every external file it names, ready for the loader. */
    public static final class Bundle {
        public String id;
        public byte[] gltf;
        public String[] uris;
        public byte[][] data;
    }

    /** A furniture model from Poly Haven's CC0 library. */
    public static String pickModel(Context c, String category) throws Exception {
        String json = new String(get(c,
                "https://api.polyhaven.com/assets?t=models&categories=" + category), "UTF-8");
        org.json.JSONObject all = new org.json.JSONObject(json);
        ArrayList<String> ids = new ArrayList<String>();
        Iterator<String> it = all.keys();
        while (it.hasNext()) {
            ids.add(it.next());
        }
        Collections.sort(ids);
        SceneLog.line("assets: " + category + " models " + ids.size());
        return ids.isEmpty() ? null : ids.get(0);
    }

    /**
     * The 1k glTF bundle: the .gltf plus the .bin and the jpgs it names. The
     * loader is given bytes for every relative uri, so it never touches the
     * network and a second load comes straight from the cache.
     */
    public static Bundle fetchModel(Context c, String id) throws Exception {
        String json = new String(get(c, "https://api.polyhaven.com/files/" + id), "UTF-8");
        org.json.JSONObject files = new org.json.JSONObject(json);
        org.json.JSONObject gltf = files.getJSONObject("gltf").getJSONObject("1k")
                .getJSONObject("gltf");
        String gltfUrl = gltf.getString("url");
        String base = gltfUrl.substring(0, gltfUrl.lastIndexOf('/') + 1);
        Bundle b = new Bundle();
        b.id = id;
        b.gltf = get(c, gltfUrl);
        org.json.JSONObject include = gltf.optJSONObject("include");
        ArrayList<String> uris = new ArrayList<String>();
        ArrayList<byte[]> datas = new ArrayList<byte[]>();
        if (include != null) {
            Iterator<String> keys = include.keys();
            while (keys.hasNext()) {
                String rel = keys.next();
                org.json.JSONObject one = include.optJSONObject(rel);
                String url = one == null ? base + rel : one.optString("url", base + rel);
                byte[] body = get(c, url);
                uris.add(rel);
                datas.add(body);
                SceneLog.line("assets: model file " + rel + " " + body.length);
            }
        }
        b.uris = uris.toArray(new String[0]);
        b.data = datas.toArray(new byte[0][]);
        SceneLog.line("assets: model " + id + " " + b.uris.length + " files");
        return b;
    }

    /** A CC0 studio HDRI from Poly Haven. 1k is 1.6 MB and lights a room. */
    public static final String HDRI = "brown_photostudio_02";

    public static byte[] fetchHdri(Context c) throws Exception {
        String json = new String(get(c, "https://api.polyhaven.com/files/" + HDRI), "UTF-8");
        org.json.JSONObject files = new org.json.JSONObject(json);
        String url = files.getJSONObject("hdri").getJSONObject("1k")
                .getJSONObject("hdr").getString("url");
        byte[] body = get(c, url);
        SceneLog.line("assets: hdri " + HDRI + " " + body.length + " bytes");
        return body;
    }

    private static byte[] readFile(File f) throws IOException {
        FileInputStream in = new FileInputStream(f);
        byte[] b = readStream(in);
        in.close();
        return b;
    }

    private static byte[] readStream(InputStream in) throws IOException {
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        byte[] buf = new byte[8192];
        int n = in.read(buf);
        while (n > 0) {
            out.write(buf, 0, n);
            n = in.read(buf);
        }
        in.close();
        return out.toByteArray();
    }
}
