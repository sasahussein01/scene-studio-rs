//! Renderer: scene pass into a linear HDR target, AgX grade pass to the
//! screen, then a small immediate-mode UI drawn on top.

use glam::{Mat4, Vec3};
use glow::HasContext;
use std::rc::Rc;

use crate::shapes;

/// How many draw calls the frame has issued. The record has to be able to say
/// whether the scene pass drew anything at all, so a black screen is not
/// mistaken for a drawing fault. Reset at the top of every frame.
static DRAWS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn draws_reset() {
    DRAWS.store(0, std::sync::atomic::Ordering::Relaxed);
}

pub fn draws_taken() -> u32 {
    DRAWS.swap(0, std::sync::atomic::Ordering::Relaxed)
}

fn drew() {
    note_draw();
}

/// One GL draw call, from any renderer. The fallback renderer counts through
/// this too, so "draw calls 0" cannot be a measurement artefact of the full
/// path being the only one that counts.
pub fn note_draw() {
    DRAWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// How many times the full renderer's draw has been entered.
static FULL_DRAWS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// How many times the UI pass was asked to draw nothing.
static UI_EMPTY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

// The primitive and its animation live in the format crate, so the renderer
// draws exactly the type the file holds and there is no conversion to get
// wrong.
pub use scene_format::{Anim, Prim};

/// The model matrix for a primitive: turn, size, then place.
pub fn prim_model(pos: Vec3, yaw: f32, scale: f32) -> Mat4 {
    Mat4::from_translation(pos)
        * Mat4::from_rotation_y(yaw)
        * Mat4::from_scale(Vec3::splat(1.2 * scale))
}

pub(crate) const SCENE_VS: &str = r#"#version 300 es
layout(location=0) in vec3 a_pos;
layout(location=1) in vec3 a_nrm;
layout(location=2) in vec3 a_col;
layout(location=3) in vec2 a_uv;
layout(location=4) in vec3 a_tan;
uniform mat4 u_viewproj;
uniform mat4 u_model;
out vec3 v_world;
out vec3 v_nrm;
out vec3 v_col;
out vec2 v_uv;
out vec3 v_tan;
void main() {
    vec4 w = u_model * vec4(a_pos, 1.0);
    v_world = w.xyz;
    v_nrm = mat3(u_model) * a_nrm;
    v_col = a_col;
    v_uv = a_uv;
    v_tan = mat3(u_model) * a_tan;
    gl_Position = u_viewproj * w;
}
"#;

pub(crate) const SCENE_FS: &str = r#"#version 300 es
precision highp float;
precision lowp sampler2DShadow;
in vec3 v_world;
in vec3 v_nrm;
in vec3 v_col;
in vec2 v_uv;
in vec3 v_tan;
// A slot either carries a base-colour image or it does not; the flag keeps
// one shader for both, so an untextured object renders exactly as before.
uniform sampler2D u_albedo;
uniform float u_has_tex;
// A tangent-space normal map, and the strength the file asked for. The flag
// keeps one shader for a surface with a map and one without.
uniform sampler2D u_normal;
uniform float u_normal_scale;
uniform float u_has_normal;
// Green is roughness, blue is metalness, both multiplied by the factors the
// material states. The flag keeps one shader for a mapped surface and one for
// a surface with a single number.
uniform sampler2D u_mr;
uniform float u_has_mr;
// 0 opaque, 1 mask. A masked texel below the cutoff is thrown away.
uniform float u_alpha_mode;
uniform float u_alpha_cutoff;
uniform float u_grid_on;
// Ambient occlusion in the red channel, and what the surface emits.
uniform sampler2D u_occl;
uniform float u_has_occl;
uniform sampler2D u_emis;
uniform float u_has_emis;
uniform vec3 u_emissive;
uniform vec3 u_cam;
uniform vec3 u_base;
uniform float u_rough;
uniform float u_metal;
uniform float u_kind;
uniform float u_shadow_on;
uniform vec3 u_sun_dir;
uniform float u_warm;
// Extra lights, a fixed small number so the loop is the same length every
// frame: a scene with none costs two skipped iterations, not a branch per
// light and not a second pass over the scene.
uniform vec3 u_light_dir[4];
uniform float u_light_warm[4];
uniform float u_light_power[4];
uniform mat4 u_light_vp;
uniform sampler2DShadow u_shadow;
// Up to 24 primitives as (centre xyz, radius), so the ground can darken
// under each one: that soft patch is what makes an object sit on the floor
// instead of hovering over it.
uniform int u_prim_count;
uniform vec4 u_prim[24];
out vec4 frag;
const vec2 SHADOW_TEXEL = vec2(1.0 / 2048.0);

vec3 l_dir() {
    // Must equal gfx::SUN_DIR: the shadow matrix and the sky glow use it too.
    return normalize(vec3(-0.55, 0.62, 0.55));
}
float sun_visibility(vec3 world, vec3 n) {
    if (u_shadow_on < 0.5) {
        return 1.0;
    }
    vec4 lp = u_light_vp * vec4(world + n * 0.13, 1.0);
    vec3 p = lp.xyz / lp.w * 0.5 + 0.5;
    if (p.x < 0.0 || p.x > 1.0 || p.y < 0.0 || p.y > 1.0 || p.z > 1.0) {
        return 1.0;
    }
    // A tighter bias looked better on the floor and put shadow acne all over
    // the sphere: the depth range is 1 to 70 over this map, so the old value
    // was worth about a quarter of a unit and this one is worth enough to
    // keep a curved surface clean.
    float bias = 0.0006 + 0.0026 * (1.0 - clamp(dot(n, l_dir()), 0.0, 1.0));
    // Twelve taps on a golden-angle spiral inside the penumbra, rotated per
    // pixel so the pattern reads as grain instead of as rings. The 3x3 box it
    // replaces gave every shadow a hard, stair-stepped edge, and a hard edge is
    // the single thing that says "shadow map" rather than "light".
    float rot = fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233))) * 43758.5453)
              * 6.2831853;
    float sum = 0.0;
    for (int i = 0; i < 12; ++i) {
        float a = float(i) * 2.39996323 + rot;
        float r = sqrt((float(i) + 0.5) / 12.0);
        vec2 offset = vec2(cos(a), sin(a)) * (r * SHADOW_TEXEL * 18.0);
        sum += texture(u_shadow, vec3(p.xy + offset, p.z - bias));
    }
    return sum / 12.0;
}

void main() {
    vec3 n = normalize(v_nrm);
    // The map bends the surface normal before any light uses it, in the
    // basis the coordinates define. Geometry stays as it is.
    if (u_has_normal > 0.5) {
        vec3 t = normalize(v_tan - n * dot(n, v_tan));
        vec3 b = cross(n, t);
        vec3 s = texture(u_normal, v_uv).xyz * 2.0 - 1.0;
        n = normalize(t * (s.x * u_normal_scale)
                    + b * (s.y * u_normal_scale)
                    + n * s.z);
    }
    vec3 v = normalize(u_cam - v_world);
    // The object's colour is the object colour times the colour this part was
    // built with, so one mesh can be a pale shade over a dark stem.
    vec3 tex_rgb = v_col;
    float tex_a = 1.0;
    if (u_has_tex > 0.5) {
        vec4 texel = texture(u_albedo, v_uv);
        tex_rgb = texel.rgb;
        tex_a = texel.a;
    }
    if (u_alpha_mode > 0.5 && tex_a < u_alpha_cutoff) {
        discard;
    }
    float ao = 1.0;
    if (u_has_occl > 0.5) {
        ao = texture(u_occl, v_uv).r;
    }
    vec3 base = u_base * tex_rgb;
    float rough = u_rough;
    float metal = u_metal;
    if (u_has_mr > 0.5) {
        vec3 mr = texture(u_mr, v_uv).rgb;
        rough = clamp(mr.g * u_rough, 0.03, 1.0);
        metal = clamp(mr.b * u_metal, 0.0, 1.0);
    }
    float ground_fog = 0.0;
    if (u_kind > 0.5) {
        vec2 g = v_world.xz;
        vec2 w1 = fwidth(g);
        vec2 d1 = abs(fract(g) - 0.5) / max(w1, vec2(1e-5));
        float minor = 1.0 - min(min(d1.x, d1.y), 1.0);
        vec2 g5 = g / 5.0;
        vec2 w5 = fwidth(g5);
        vec2 d5 = abs(fract(g5) - 0.5) / max(w5, vec2(1e-5));
        float major = 1.0 - min(min(d5.x, d5.y), 1.0);
        float dist = length(v_world.xz - u_cam.xz);
        float fade = 1.0 - smoothstep(12.0, 62.0, dist);
        base = vec3(0.024, 0.027, 0.034);
        // The floor can be a clean shadow catcher: same surface, same contact
        // shadows, no grid lines.
        if (u_grid_on > 0.5) {
            base = mix(base, vec3(0.068, 0.075, 0.090), minor * 0.22 * fade);
            base = mix(base, vec3(0.125, 0.138, 0.166), major * 0.46 * fade);
        }
        ground_fog = smoothstep(22.0, 95.0, dist);
        float contact = 0.0;
        for (int i = 0; i < 24; ++i) {
            if (i >= u_prim_count) {
                break;
            }
            float d = length(v_world.xz - u_prim[i].xz);
            contact = max(contact, 1.0 - smoothstep(u_prim[i].w * 0.26,
                                                    u_prim[i].w * 1.02, d));
        }
        base *= mix(1.0, 0.14, contact * contact);
        rough = 0.7;
        metal = 0.0;
    }
    // A studio pool: the light is brightest where the objects are and falls
    // away across the floor, so the scene reads as lit rather than as a
    // viewport with a grid in it.
    float pool = 1.0;
    if (u_kind > 0.5) {
        float r = length(v_world.xz - vec2(0.15, 0.15));
        pool = mix(0.34, 1.0, 1.0 - smoothstep(1.5, 9.5, r));
    }
    // Key: warm, hard shadow, so every surface has a lit side and a dark one.
    vec3 l = u_sun_dir;
    // Warm at one end, cool at the other: the same light, two moods.
    vec3 key_col = mix(vec3(0.80, 0.88, 1.10), vec3(1.18, 1.02, 0.80), u_warm) * 1.05;
    // Fill: cool, from the opposite side, no shadow, low.
    vec3 fl = normalize(vec3(-0.62, 0.28, -0.72));
    vec3 fill_col = vec3(0.42, 0.56, 0.88) * 0.20;
    float ndl = max(dot(n, l), 0.0);
    float ndf = max(dot(n, fl), 0.0);
    float vis = sun_visibility(v_world, n);
    vec3 albedo = base * (1.0 - metal);
    vec3 col = albedo * (key_col * ndl * vis + fill_col * ndf) * pool;
    // Just enough sky to keep the shadow side readable, not enough to flatten it.
    float up = n.y * 0.5 + 0.5;
    col += albedo * mix(vec3(0.005, 0.007, 0.010), vec3(0.032, 0.042, 0.064), up) * pool * ao;
    vec3 f0 = mix(vec3(0.05), base, metal);
    // GGX instead of a Blinn-Phong power: one number, roughness, then controls
    // how wide a highlight is and how it falls off at the edge. The power term
    // could only ever make a pinprick or a smear.
    vec3 h = normalize(l + v);
    float ndh = max(dot(n, h), 0.0);
    float ndv = max(dot(n, v), 1.0e-4);
    float a = max(rough * rough, 0.002);
    float a2 = a * a;
    float dd = ndh * ndh * (a2 - 1.0) + 1.0;
    float D = a2 / (3.14159265 * dd * dd);
    float k = (rough + 1.0) * (rough + 1.0) * 0.125;
    float G = (ndl / (ndl * (1.0 - k) + k)) * (ndv / (ndv * (1.0 - k) + k));
    vec3 F = f0 + (vec3(1.0) - f0) * pow(1.0 - max(dot(h, v), 0.0), 5.0);
    col += F * (D * G / (4.0 * ndl * ndv + 1.0e-4)) * 2.9 * vis * ndl;
    vec3 hf = normalize(fl + v);
    col += f0 * pow(max(dot(n, hf), 0.0), 48.0) * 0.30 * ndf;
    // Extra lights: the same key light maths as the sun, no shadow map of
    // their own, added after it. A scene with none adds nothing at all.
    for (int li = 0; li < 4; li++) {
        float power = u_light_power[li];
        if (power > 0.001) {
            vec3 ld = u_light_dir[li];
            float nd = max(dot(n, ld), 0.0);
            vec3 lc = mix(vec3(0.80, 0.88, 1.10), vec3(1.18, 1.02, 0.80), u_light_warm[li]) * power;
            col += albedo * lc * nd * pool;
            vec3 hl = normalize(ld + v);
            col += f0 * pow(max(dot(n, hl), 0.0), 48.0) * 0.25 * power * nd;
        }
    }
    // Kicker: a point light close to the scene. A directional light alone
    // gives every face of a cube one flat tone, which is what made the
    // primitives read as coloured paper; falloff across a face gives form.
    vec3 kp = vec3(3.2, 3.6, 2.6);
    vec3 kd = kp - v_world;
    float kd2 = dot(kd, kd);
    vec3 kl = kd * inversesqrt(max(kd2, 1e-4));
    float kndl = max(dot(n, kl), 0.0);
    col += albedo * vec3(1.00, 0.97, 0.92) * kndl * 5.2 / (1.0 + kd2 * 0.55);
    // Sky reflection: edges pick up the sky, so shapes separate from the
    // background and glossy presets get a highlight without a probe.
    // A small sky to reflect: cool above, warm at the horizon, a sun disc, and
    // a dim floor bounce below. A two-tone gradient could not tell a metal
    // anything about the room it is standing in, which is why every metal
    // preset read as the same grey.
    vec3 R = reflect(-v, n);
    vec3 Rr = normalize(mix(R, n, rough * 0.85));
    float upr = clamp(Rr.y * 0.5 + 0.5, 0.0, 1.0);
    // The horizon is the warm end of the sky, and it is what a pale surface
    // picks up at its edges. It was far enough into orange that a neutral
    // shade reflected it as salmon at the default warmth, so the warm end is
    // pulled back toward neutral: the slider still warms the scene, but the
    // default is a daylight sky rather than a sunset.
    vec3 sky_h = mix(vec3(0.34, 0.35, 0.38), vec3(0.56, 0.52, 0.46), u_warm);
    vec3 sky_z = mix(vec3(0.13, 0.16, 0.24), vec3(0.20, 0.21, 0.26), u_warm);
    vec3 env = mix(sky_h, sky_z, smoothstep(0.46, 1.0, upr));
    env = mix(env, vec3(0.045, 0.045, 0.050), smoothstep(0.46, 0.05, upr));
    float sdisc = max(dot(Rr, l), 0.0);
    env += mix(vec3(0.80, 0.88, 1.00), vec3(1.00, 0.90, 0.72), u_warm)
         * pow(sdisc, 220.0) * 2.4;
    float fres = pow(1.0 - max(dot(n, v), 0.0), 4.0);
    // Metals take their colour from what they reflect, so the sky term is
    // tinted by the base colour: without this a metal preset reads as a
    // black hole in the frame.
    // Metal reflects at every angle, not only at a grazing one: the old term
    // gave it 5% of the sky head on, which is why the metal preset read as
    // flat grey plastic. A dielectric keeps the narrow Fresnel.
    // A rough dielectric does not mirror the sky at a grazing angle; it
    // scatters it. Without this the Fresnel term goes to nearly one on every
    // surface seen edge-on, and a brown table top takes on the whole blue sky
    // and turns pink. That is what made the room look like plastic.
    float refl_edge = mix(1.0, 0.12, smoothstep(0.15, 0.85, rough));
    float f_refl = mix(0.05 + 0.95 * fres * refl_edge, 0.52 + 0.48 * fres, metal);
    col += env * mix(vec3(1.0), base * 1.85, metal) * f_refl * mix(1.0, 0.34, rough) * ao;
    // Brushed metal: a vertical band of light across the surface. There is no
    // probe to reflect, so without this a metal preset is a silhouette.
    // A tall strip light, reflected: bright where the surface faces it and
    // dark away from it, constant down the height, which is the vertical
    // gradient a brushed cylinder shows in a studio.
    vec2 flat_n = normalize(n.xz + vec2(1e-4));
    vec2 strip_dir = normalize(vec2(-0.55, -0.83));
    float strip = pow(max(dot(flat_n, strip_dir), 0.0), 2.4);
    float top = smoothstep(-0.2, 0.9, v_world.y);
    vec3 brushed = mix(vec3(0.055, 0.060, 0.070), vec3(0.72, 0.75, 0.82), strip);
    col += brushed * metal * (0.42 + 0.58 * top) * 0.40;
    // Rim: a bright edge where the surface turns away, so shapes separate
    // from the sky instead of melting into it.
    float rim = pow(1.0 - max(dot(n, v), 0.0), 4.0);
    // The rim is light from the sky behind the object, so it is tinted by the
    // surface it lands on: adding a fixed blue glow made every edge-on face
    // read blue-pink whatever it was made of, which is half of why the room
    // looked like plastic.
    float rim_tint = clamp(dot(base, vec3(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
    col += vec3(0.34, 0.46, 0.72) * rim * 0.30 * (0.18 + 0.82 * rim_tint);
    // Far ground fades out rather than to a fog colour: the post pass draws
    // the backdrop through it, so the plane meets the sky with no seam and
    // no second colour to keep in sync.
    // A surface that glows adds its own light, unlit and unoccluded.
    if (u_has_emis > 0.5) {
        col += u_emissive * texture(u_emis, v_uv).rgb;
    } else {
        col += u_emissive;
    }
    // The floor is a set, not a landscape: it ends, softly, so the backdrop
    // is a wall standing behind the objects instead of a strip above a
    // horizon. The edge is a fade in the same alpha the far ground already
    // uses, so there is no second colour to keep in sync.
    float edge = 1.0 - smoothstep(8.5, 13.5, max(abs(v_world.x), abs(v_world.z)));
    frag = vec4(col, (1.0 - ground_fog) * edge);
}
"#;

pub(crate) const SHADOW_VS: &str = r#"#version 300 es
layout(location=0) in vec3 a_pos;
uniform mat4 u_light_vp;
uniform mat4 u_model;
void main() {
    gl_Position = u_light_vp * u_model * vec4(a_pos, 1.0);
}
"#;

pub(crate) const SHADOW_FS: &str = r#"#version 300 es
precision mediump float;
void main() {
}
"#;

pub(crate) const POST_VS: &str = r#"#version 300 es
out vec2 v_uv;
void main() {
    vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    v_uv = p;
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
"#;

// AgX (Troy Sobotka) with the punchy grade in front of the curve, using the
// constants the shipped Unity build measured. Input is linear HDR, output is
// gamma-encoded display values.
pub(crate) const POST_FS: &str = r#"#version 300 es
precision highp float;
in vec2 v_uv;
uniform sampler2D u_scene;
uniform float u_exposure;
uniform float u_punch;
uniform float u_sat;
uniform float u_vignette;
uniform mat4 u_inv_vp;
uniform mat4 u_vp;
uniform sampler2D u_depth;
uniform float u_ao;
uniform vec3 u_cam;
uniform vec3 u_sun;
uniform vec2 u_res;
uniform vec3 u_back_horizon;
uniform vec3 u_back_zenith;
out vec4 frag;
// World position of the nearest surface at this pixel, from the depth buffer.
vec3 world_at(vec2 uv) {
    float d = texture(u_depth, uv).r;
    vec4 p = u_inv_vp * vec4(uv * 2.0 - 1.0, d * 2.0 - 1.0, 1.0);
    return p.xyz / p.w;
}
// Eight points in a hemisphere around the surface; a point counts as blocked
// when something is closer along that direction than the sample itself.
float hash12(vec2 p) {
    return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453);
}
// Twelve golden-angle samples, rotated per pixel so the pattern reads as
// grain instead of diagonal streaks, and a radius that grows with distance
// so a far surface does not get a hemisphere bigger than itself.
float occlusion(vec3 P, vec3 N, float jitter) {
    float rad = clamp(length(P - u_cam) * 0.042, 0.09, 0.60);
    float occ = 0.0;
    for (int i = 0; i < 12; ++i) {
        float a = (float(i) + jitter) * 2.39996323;
        float r = sqrt((float(i) + 0.5) / 12.0);
        vec3 dir = normalize(N + vec3(cos(a), 0.0, sin(a)) * 0.85 + vec3(0.0, 0.32, 0.0));
        vec3 S = P + dir * (rad * r);
        vec4 cp = u_vp * vec4(S, 1.0);
        vec2 suv = cp.xy / cp.w * 0.5 + 0.5;
        if (suv.x < 0.002 || suv.x > 0.998 || suv.y < 0.002 || suv.y > 0.998) {
            continue;
        }
        vec3 W = world_at(suv);
        // Judge the sample against the surface plane instead of raw distance:
        // a flat face then reads as unoccluded no matter how the depth
        // reconstruction rounds, which is what turned every surface to grain.
        vec3 d = P - W;
        // Two tests: the sample has to be nearer than the point we cast
        // toward, and it has to sit behind this surface's plane. The plane
        // test alone darkens the middle of a sphere, because the surface
        // curves away from its own tangent plane.
        if (length(d) < length(S - P) * 0.92) {
            float sink = dot(d, N) / rad;
            occ += clamp((sink - 0.30) * 1.6, 0.0, 1.0);
        }
    }
    return clamp(1.0 - occ / 12.0 * u_ao * 2.1, 0.0, 1.0);
}
vec3 to2020(vec3 v) {
    return vec3(
        dot(vec3(0.842479062253094, 0.0423282422610123, 0.0423756549057051), v),
        dot(vec3(0.0784335999999992, 0.878468636469772, 0.0784336), v),
        dot(vec3(0.0792237451477643, 0.0791661274605434, 0.879142973793104), v));
}
vec3 from2020(vec3 v) {
    return vec3(
        dot(vec3(1.19687900512017, -0.0528968517574562, -0.0529716355144438), v),
        dot(vec3(-0.0980208811401368, 1.15190312990417, -0.0980434501171241), v),
        dot(vec3(-0.0990297440797205, -0.0989611768448433, 1.15107367264116), v));
}
void main() {
    vec4 s = texture(u_scene, v_uv);
    // The scene pass clears alpha to zero and the ground fades its own alpha
    // out with distance, so alpha is a coverage mask the backdrop is drawn
    // through.
    vec3 c = s.rgb;
    // Cheap bloom: eight taps around the pixel, only what is above white.
    vec3 glow = vec3(0.0);
    for (int i = 0; i < 8; ++i) {
        float a = float(i) * 0.7853982;
        vec2 o = vec2(cos(a), sin(a)) * (2.6 / u_res);
        glow += max(texture(u_scene, v_uv + o).rgb - vec3(0.85), vec3(0.0));
    }
    c += glow * 0.075;
    if (u_ao > 0.001 && s.a > 0.5) {
        vec3 P = world_at(v_uv);
        vec3 N = normalize(cross(dFdx(P), dFdy(P)));
        if (dot(N, P - u_cam) > 0.0) {
            N = -N;
        }
        float fade = clamp(1.0 - length(P - u_cam) / 45.0, 0.0, 1.0);
        float ao = occlusion(P, N, hash12(gl_FragCoord.xy));
        c *= mix(1.0, ao, fade);
    }
    c *= u_exposure;
    float l = dot(c, vec3(0.2126, 0.7152, 0.0722));
    c = mix(vec3(l), c, 1.0 + 0.35 * u_punch * u_sat);
    c *= 1.0 + 0.06 * u_punch;
    c = max(c, 0.0);
    c = to2020(c);
    c = clamp(log2(max(c, vec3(1e-10))), vec3(-12.47393), vec3(4.026069));
    c = (c + 12.47393) / (4.026069 + 12.47393);
    vec3 x2 = c * c;
    vec3 x4 = x2 * x2;
    c = 15.5 * (x4 * x2) - 40.14 * (x4 * c) + 31.96 * x4 - 6.868 * (x2 * c)
        + 0.4298 * x2 + 0.1191 * c - 0.00232;
    c = from2020(c);
    c = max(c, 0.0);
    // The AgX shoulder pulls colour toward white, which is what turned the
    // red cube pink. Put the chroma back after the curve, in display values,
    // where it survives, and keep a touch of contrast.
    float lum = dot(c, vec3(0.2126, 0.7152, 0.0722));
    c = mix(vec3(lum), c, 1.60);
    c = clamp(c, 0.0, 1.0);
    // Contrast, pivoted on the scene's own mid tone. Measured on the default
    // frame, the old curve left 90% of the scene inside 0.18..0.58: the
    // objects and the floor sat in one flat band and every silhouette read as
    // a cut-out. A deeper shadow end and a higher shoulder give the lit faces
    // somewhere to reach and the shadow side somewhere to fall, and the hue
    // is untouched because the stretch is the same in all three channels.
    c = clamp((c * c * (3.0 - 2.0 * c) * 0.40 + c * 0.60 - 0.42) * 1.14 + 0.42, 0.0, 1.0);
    // Backdrop, in display values after the grade, so it reads as the tone it
    // is written as: a studio wall, dark at the zenith and lighter at the
    // horizon, with a soft glow where the sun sits.
    vec4 far = u_inv_vp * vec4(v_uv * 2.0 - 1.0, 1.0, 1.0);
    vec3 vdir = normalize(far.xyz / far.w - u_cam);
    float vup = clamp(vdir.y * 0.5 + 0.5, 0.0, 1.0);
    vec3 backdrop = mix(u_back_horizon, u_back_zenith, smoothstep(0.500, 1.000, vup));
    // The wall catches light off the floor at its base. Without that band the
    // backdrop is a flat field and the floor's soft edge lands on nothing; with
    // it the eye reads a wall standing behind the set.
    float base_glow = exp(-max(vup - 0.500, 0.0) * 26.0) * smoothstep(0.462, 0.530, vup);
    backdrop += u_back_horizon * base_glow * 0.70;
    float sd = max(dot(vdir, u_sun), 0.0);
    backdrop += vec3(0.55, 0.46, 0.34) * pow(sd, 14.0) * 0.10;
    c = mix(backdrop, c, clamp(s.a, 0.0, 1.0));
    vec2 d = v_uv - 0.5;
    c *= clamp(1.0 - u_vignette * dot(d, d) * 2.2, 0.0, 1.0);
    // The AgX sigmoid already lands in display values: the shipped Unity
    // build measured 0.18 -> 0.215 and 4.0 -> 0.995 straight out of it.
    float n = fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233))) * 43758.5453);
    c += (n - 0.5) / 255.0;
    frag = vec4(c, 1.0);
}
"#;

pub(crate) const UI_VS: &str = r#"#version 300 es
layout(location=0) in vec2 a_pos;
layout(location=1) in vec4 a_color;
layout(location=2) in vec2 a_local;
layout(location=3) in float a_shape;
layout(location=4) in vec2 a_uv;
uniform vec2 u_res;
out vec4 v_color;
out vec2 v_local;
out float v_shape;
out vec2 v_uv;
void main() {
    vec2 p = a_pos / u_res * 2.0 - 1.0;
    gl_Position = vec4(p.x, -p.y, 0.0, 1.0);
    v_color = a_color;
    v_local = a_local;
    v_shape = a_shape;
    v_uv = a_uv;
}
"#;

pub(crate) const UI_FS: &str = r#"#version 300 es
precision highp float;
in vec4 v_color;
in vec2 v_local;
in float v_shape;
in vec2 v_uv;
uniform sampler2D u_atlas;
uniform float u_progress;
out vec4 frag;
float sd_box(vec2 p, vec2 b, float r) {
    vec2 q = abs(p) - b + r;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}
void main() {
    vec2 p = v_local;
    float d;
    // Tested before the rounding: int() truncates towards zero, so a -1.0
    // shape would round up to 0 and read as a box.
    int shape = int(v_shape + 0.5);
    if (v_shape < 0.0) {
        // A glyph: the page holds coverage in its one channel, and the colour
        // comes from the quad.
        frag = vec4(v_color.rgb, v_color.a * texture(u_atlas, v_uv).r);
        return;
    }
    if (shape == 1) {
        d = length(p) - 0.86;
    } else if (shape == 2) {
        d = min(sd_box(p, vec2(0.78, 0.24), 0.06), sd_box(p, vec2(0.24, 0.78), 0.06));
    } else if (shape == 3) {
        d = max(abs(p.x) * 0.866 + p.y * 0.5, -p.y - 0.10) - 0.62;
    } else if (shape == 4) {
        float ang = atan(p.x, p.y);
        float a = ang < 0.0 ? ang + 6.2831853 : ang;
        float ring = abs(length(p) - 0.74) - 0.11;
        float on = a < u_progress * 6.2831853 ? 1.0 : 0.0;
        d = mix(1.0, ring, on);
    } else if (shape == 7) {
        // Full bleed with a small radius: a sheet or a row that fills the
        // rect it was given, so the geometry and the pixels agree.
        d = sd_box(p, vec2(1.0), 0.10);
    } else if (shape == 6) {
        d = sd_box(p, vec2(0.88), 0.06);
    } else if (shape == 5) {
        d = max(length(p) - 0.86, -(length(p) - 0.44));
    } else {
        d = sd_box(p, vec2(0.88), 0.34);
    }
    float aa = fwidth(d) * 1.2;
    float alpha = 1.0 - smoothstep(-aa, aa, d);
    frag = vec4(v_color.rgb, v_color.a * alpha);
}
"#;

/// One uploaded primitive: its mesh, the maps the file gave it, and what its
/// material said. A built-in shape is a single part with no maps.
pub struct PartGpu {
    mesh: Mesh,
    tex: Option<glow::Texture>,
    nrm: Option<glow::Texture>,
    mr: Option<glow::Texture>,
    occl: Option<glow::Texture>,
    emis: Option<glow::Texture>,
    mat: Option<crate::glb::Material>,
}

/// What the app hands the renderer for one primitive of an imported file.
pub struct PartInput {
    pub verts: Vec<f32>,
    pub idx: Vec<u16>,
    pub base: Option<(u32, u32, Vec<u8>)>,
    pub normal: Option<(u32, u32, Vec<u8>)>,
    pub mr: Option<(u32, u32, Vec<u8>)>,
    pub occlusion: Option<(u32, u32, Vec<u8>)>,
    pub emissive: Option<(u32, u32, Vec<u8>)>,
    pub mat: Option<crate::glb::Material>,
}

pub struct Mesh {
    vao: glow::VertexArray,
    #[allow(dead_code)]
    vbo: glow::Buffer,
    #[allow(dead_code)]
    ibo: glow::Buffer,
    count: i32,
}

pub struct Target {
    fbo: glow::Framebuffer,
    color: glow::Texture,
    depth: glow::Renderbuffer,
    /// Depth as a texture when the driver allows it, which is what ambient
    /// occlusion reads. None means a plain renderbuffer and no occlusion.
    depth_tex: Option<glow::Texture>,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Copy)]
pub struct Shadow {
    fbo: glow::Framebuffer,
    tex: glow::Texture,
    size: i32,
}

pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: Vec3,
}

impl Camera {
    pub fn new() -> Camera {
        Camera {
            yaw: 0.48,
            pitch: 0.34,
            distance: 6.6,
            target: Vec3::new(0.0, 0.52, 0.0),
        }
    }

    pub fn eye(&self) -> Vec3 {
        let cp = self.pitch.cos();
        self.target
            + Vec3::new(
                self.distance * cp * self.yaw.sin(),
                self.distance * self.pitch.sin(),
                self.distance * cp * self.yaw.cos(),
            )
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        let proj = Mat4::perspective_rh_gl(50f32.to_radians(), aspect.max(0.05), 0.1, 200.0);
        let view = Mat4::look_at_rh(self.eye(), self.target, Vec3::Y);
        proj * view
    }
}

pub struct Renderer {
    gl: Rc<glow::Context>,
    scene_prog: glow::Program,
    post_prog: glow::Program,
    ui_prog: glow::Program,
    shadow_prog: glow::Program,
    /// The last GL error this frame, and which pass raised it. The app's
    /// fallback reads it, so checking here does not hide the error from the
    /// thing that decides whether this renderer can draw at all.
    stage_error: u32,
    shadow: Option<Shadow>,
    meshes: Vec<Mesh>,
    /// The built-in objects, by slot.
    library: Vec<Mesh>,
    /// Models read from files, by slot. A slot with no file behind it draws
    /// nothing, so a scene that lost its model shows an empty space rather
    /// than the wrong object.
    /// Every primitive of every imported file, by slot. A file can hold more
    /// than one material, so a slot holds a list.
    imported: Vec<Vec<PartGpu>>,
    ground: Mesh,
    empty_vao: glow::VertexArray,
    ui_vao: glow::VertexArray,
    ui_vbo: glow::Buffer,
    ui_atlas: glow::Texture,
    targets: Vec<Target>,
    /// A 1x1 white texture, bound on every map unit before a draw so no
    /// sampler is ever left pointing at whatever happened to be on unit 0.
    white: glow::Texture,
    /// The look of the set: which backdrop tone, and whether the floor draws
    /// its grid or is a clean shadow catcher.
    look_backdrop: u8,
    look_floor: bool,
    /// Draw the end-pose markers. On for the editor, off for the export: they
    /// are an aid to placing a move, not part of the film.
    markers: bool,
    /// Where on the screen the graded frame goes. (0, 0) is the whole
    /// framebuffer, which is what the export and a full-bleed editor want.
    dst_origin: (i32, i32),
    /// The whole framebuffer, so the space outside the box can be cleared.
    screen: (i32, i32),
    /// Set when a frame has panicked and the scene is being retried with the
    /// parts a mobile driver is most likely to trip over switched off.
    safe: bool,
    pub width: i32,
    pub height: i32,
}

fn compile(gl: &glow::Context, vs: &str, fs: &str, name: &str) -> Option<glow::Program> {
    unsafe {
        let prog = match gl.create_program() {
            Ok(p) => p,
            Err(e) => {
                log::error!("{}: cannot create program: {}", name, e);
                return None;
            }
        };
        let mut shaders = Vec::new();
        let mut ok = true;
        for (kind, src) in [(glow::VERTEX_SHADER, vs), (glow::FRAGMENT_SHADER, fs)] {
            let sh = match gl.create_shader(kind) {
                Ok(s) => s,
                Err(e) => {
                    log::error!("{}: cannot create shader: {}", name, e);
                    ok = false;
                    continue;
                }
            };
            gl.shader_source(sh, src);
            gl.compile_shader(sh);
            if !gl.get_shader_compile_status(sh) {
                log::error!("{} shader: {}", name, gl.get_shader_info_log(sh));
                ok = false;
            }
            gl.attach_shader(prog, sh);
            shaders.push(sh);
        }
        if ok {
            gl.link_program(prog);
            if !gl.get_program_link_status(prog) {
                log::error!("{} link: {}", name, gl.get_program_info_log(prog));
                ok = false;
            }
        }
        for sh in shaders {
            gl.detach_shader(prog, sh);
            gl.delete_shader(sh);
        }
        if !ok {
            gl.delete_program(prog);
            log::warn!("{} program not usable", name);
            return None;
        }
        Some(prog)
    }
}

/// Paints the whole surface one flat colour. Needs no shaders and no
/// buffers, so it works even when nothing else does: it is how the app
/// stays visible and says which failure class it hit.
pub fn clear(gl: &glow::Context, c: [f32; 4]) {
    unsafe {
        gl.disable(glow::SCISSOR_TEST);
        gl.disable(glow::DEPTH_TEST);
        gl.clear_color(c[0], c[1], c[2], c[3]);
        gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
    }
}

/// The same failure screen the no-GL path paints, drawn with the scissor
/// rectangle: the failure colour, then the code, the reason and the row of
/// steps, all from one shared layout. Needs no shader, no buffer and no state
/// that a half-built renderer could have left broken, which is the situation
/// it exists for.
pub fn failure(gl: &glow::Context, w: i32, h: i32, stage: i32, total: i32, f: &crate::paint::Failure) {
    let (bg, blocks) = crate::paint::plan(w, h, stage, total, Some(f));
    clear(
        gl,
        [
            bg.0 as f32 / 255.0,
            bg.1 as f32 / 255.0,
            bg.2 as f32 / 255.0,
            1.0,
        ],
    );
    unsafe {
        gl.enable(glow::SCISSOR_TEST);
        for b in blocks {
            // plan() works in window pixels from the top left; GL counts from
            // the bottom left.
            gl.scissor(b.x, h - b.y - b.h, b.w, b.h);
            gl.clear_color(
                b.rgb.0 as f32 / 255.0,
                b.rgb.1 as f32 / 255.0,
                b.rgb.2 as f32 / 255.0,
                1.0,
            );
            gl.clear(glow::COLOR_BUFFER_BIT);
        }
        gl.disable(glow::SCISSOR_TEST);
    }
}

/// Nine floats a vertex: position, normal, colour. Every mesh that existed
/// before textures goes through here and gets a zero coordinate, so the one
/// layout and the one shader serve both kinds and an untextured object is
/// drawn from the same numbers as before.
fn mesh(gl: &glow::Context, verts: &[f32], indices: &[u16]) -> Mesh {
    let mut widened = Vec::with_capacity(verts.len() / 9 * 14);
    for v in verts.chunks(9) {
        widened.extend_from_slice(v);
        widened.extend_from_slice(&[0.0, 0.0]);
        widened.extend_from_slice(&[0.0, 0.0, 0.0]);
    }
    mesh_uv(gl, &widened, indices)
}

/// Fourteen floats a vertex: position, normal, colour, coordinate, tangent.
/// The coordinate is what an image is sampled with; the tangent is what a
/// normal map is read in.
fn mesh_uv(gl: &glow::Context, verts: &[f32], indices: &[u16]) -> Mesh {
    unsafe {
        let vao = gl.create_vertex_array().expect("vao");
        gl.bind_vertex_array(Some(vao));
        let vbo = gl.create_buffer().expect("vbo");
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
        gl.buffer_data_u8_slice(
            glow::ARRAY_BUFFER,
            bytemuck::cast_slice(verts),
            glow::STATIC_DRAW,
        );
        let ibo = gl.create_buffer().expect("ibo");
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ibo));
        gl.buffer_data_u8_slice(
            glow::ELEMENT_ARRAY_BUFFER,
            bytemuck::cast_slice(indices),
            glow::STATIC_DRAW,
        );
        let stride = 14 * 4;
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, stride, 0);
        gl.enable_vertex_attrib_array(1);
        gl.vertex_attrib_pointer_f32(1, 3, glow::FLOAT, false, stride, 3 * 4);
        gl.enable_vertex_attrib_array(2);
        gl.vertex_attrib_pointer_f32(2, 3, glow::FLOAT, false, stride, 6 * 4);
        gl.enable_vertex_attrib_array(3);
        gl.vertex_attrib_pointer_f32(3, 2, glow::FLOAT, false, stride, 9 * 4);
        gl.enable_vertex_attrib_array(4);
        gl.vertex_attrib_pointer_f32(4, 3, glow::FLOAT, false, stride, 11 * 4);
        gl.bind_vertex_array(None);
        Mesh {
            vao,
            vbo,
            ibo,
            count: indices.len() as i32,
        }
    }
}

fn cube_geometry() -> (Vec<f32>, Vec<u16>) {
    let faces: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
        ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ([0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
        ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
        ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
    ];
    let mut verts = Vec::new();
    let mut indices = Vec::new();
    for (f, (n, u, v)) in faces.iter().enumerate() {
        for (su, sv) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            for k in 0..3 {
                verts.push(n[k] * 0.5 + u[k] * 0.5 * su + v[k] * 0.5 * sv);
            }
            verts.extend_from_slice(n);
        }
        let b = (f * 4) as u16;
        indices.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    }
    (verts, indices)
}

fn ground_geometry() -> (Vec<f32>, Vec<u16>) {
    let s = 60.0f32;
    let verts = vec![
        -s, 0.0, -s, 0.0, 1.0, 0.0, s, 0.0, -s, 0.0, 1.0, 0.0, s, 0.0, s, 0.0, 1.0, 0.0, -s, 0.0, s,
        0.0, 1.0, 0.0,
    ];
    (verts, vec![0, 1, 2, 0, 2, 3])
}

impl Renderer {
    pub fn new(gl: Rc<glow::Context>, width: i32, height: i32) -> Option<Renderer> {
        let scene_prog = compile(&gl, SCENE_VS, SCENE_FS, "scene")?;
        let post_prog = compile(&gl, POST_VS, POST_FS, "post")?;
        let ui_prog = compile(&gl, UI_VS, UI_FS, "ui")?;
        let shadow_prog = compile(&gl, SHADOW_VS, SHADOW_FS, "shadow")?;
        let shadow = create_shadow(&gl, 2048);
        let (gv, gi) = ground_geometry();
        let gv = shapes::widen(&gv);
        let ground = mesh(&gl, &gv, &gi);
        let meshes: Vec<Mesh> = (0..shapes::SHAPE_COUNT)
            .map(|i| {
                let (v, idx) = shapes::geometry(i as u8);
                mesh(&gl, &v, &idx)
            })
            .collect();
        // The objects built into the app. One mesh each, uploaded once.
        let library: Vec<Mesh> = (0..shapes::LIBRARY_COUNT)
            .map(|i| {
                let (v, idx) = shapes::library_geometry(i);
                mesh(&gl, &v, &idx)
            })
            .collect();
        let (empty_vao, ui_vao, ui_vbo) = unsafe {
            let empty = gl.create_vertex_array().expect("empty vao");
            let uvao = gl.create_vertex_array().expect("ui vao");
            gl.bind_vertex_array(Some(uvao));
            let uvbo = gl.create_buffer().expect("ui vbo");
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(uvbo));
            let stride = 11 * 4;
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, stride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 4, glow::FLOAT, false, stride, 2 * 4);
            gl.enable_vertex_attrib_array(2);
            gl.vertex_attrib_pointer_f32(2, 2, glow::FLOAT, false, stride, 6 * 4);
            gl.enable_vertex_attrib_array(3);
            gl.vertex_attrib_pointer_f32(3, 1, glow::FLOAT, false, stride, 8 * 4);
            gl.enable_vertex_attrib_array(4);
            gl.vertex_attrib_pointer_f32(4, 2, glow::FLOAT, false, stride, 9 * 4);
            gl.bind_vertex_array(None);
            (empty, uvao, uvbo)
        };
        // The chrome's typeface page. One byte a texel of coverage, so it is a
        // single-channel texture and the shader reads the alpha it multiplies.
        let ui_atlas = unsafe {
            let t = gl.create_texture().expect("atlas");
            gl.bind_texture(glow::TEXTURE_2D, Some(t));
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::R8 as i32,
                crate::ui_font::WIDTH as i32,
                crate::ui_font::HEIGHT as i32,
                0,
                glow::RED,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(crate::ui_font::PAGE)),
            );
            gl.bind_texture(glow::TEXTURE_2D, None);
            t
        };
        let targets = vec![create_target(&gl, width.max(1), height.max(1))];
        unsafe {
            // Every framebuffer this renderer binds, checked once, with its
            // name: an incomplete framebuffer makes every draw into it invalid
            // and the error arrives far from the cause.
            for (name, fbo) in [("scene target", targets[0].fbo)] {
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
                let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
                log::info!(
                    "{} framebuffer {:#06x} at {}x{}",
                    name,
                    status,
                    width.max(1),
                    height.max(1)
                );
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
        let white = unsafe {
            let t = gl.create_texture().expect("white tex");
            gl.bind_texture(glow::TEXTURE_2D, Some(t));
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::NEAREST as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                1,
                1,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&[255, 255, 255, 255])),
            );
            gl.bind_texture(glow::TEXTURE_2D, None);
            t
        };
        unsafe {
            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LESS);
            gl.disable(glow::CULL_FACE);
            gl.clear_color(0.0, 0.0, 0.0, 1.0);
        }
        log::info!("renderer ready {}x{}", width, height);
        Some(Renderer {
            gl,
            scene_prog,
            post_prog,
            ui_prog,
            shadow_prog,
            stage_error: 0,
            shadow,
            meshes,
            library,
            imported: Vec::new(),
            ground,
            empty_vao,
            ui_vao,
            ui_vbo,
            ui_atlas,
            targets,
            white,
            safe: false,
            look_backdrop: 0,
            look_floor: true,
            markers: true,
            dst_origin: (0, 0),
            screen: (0, 0),
            width,
            height,
        })
    }

    /// Upload a model read from a file into a slot.
    pub fn set_imported(&mut self, slot: usize, verts: &[f32], idx: &[u16]) {
        let m = mesh(&self.gl, &shapes::widen(verts), idx);
        self.set_parts(
            slot,
            vec![PartInput {
                verts: Vec::new(),
                idx: Vec::new(),
                base: None,
                normal: None,
                mr: None,
                occlusion: None,
                emissive: None,
                mat: None,
            }],
            Some(m),
        );
    }

    /// Upload every primitive of an imported file into a slot, each with the
    /// maps and the material it named.
    pub fn set_imported_parts(&mut self, slot: usize, parts: Vec<PartInput>) {
        self.set_parts(slot, parts, None);
    }

    fn set_parts(&mut self, slot: usize, parts: Vec<PartInput>, ready: Option<Mesh>) {
        let mut list: Vec<PartGpu> = Vec::with_capacity(parts.len());
        for (i, part) in parts.into_iter().enumerate() {
            let mesh = match (&ready, i) {
                (Some(m), 0) if part.verts.is_empty() => Mesh {
                    vao: m.vao,
                    vbo: m.vbo,
                    ibo: m.ibo,
                    count: m.count,
                },
                _ => mesh_uv(&self.gl, &part.verts, &part.idx),
            };
            list.push(PartGpu {
                mesh,
                tex: part.base.and_then(|t| self.upload_texture(t)),
                nrm: part.normal.and_then(|t| self.upload_texture(t)),
                mr: part.mr.and_then(|t| self.upload_texture(t)),
                occl: part.occlusion.and_then(|t| self.upload_texture(t)),
                emis: part.emissive.and_then(|t| self.upload_texture(t)),
                mat: part.mat,
            });
        }
        while self.imported.len() <= slot {
            self.imported.push(Vec::new());
        }
        self.imported[slot] = list;
    }

    /// One texture upload, used for every map a file can carry.
    fn upload_texture(&self, (w, h, px): (u32, u32, Vec<u8>)) -> Option<glow::Texture> {
        unsafe {
            let t = self.gl.create_texture().ok()?;
            self.gl.bind_texture(glow::TEXTURE_2D, Some(t));
            self.gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA as i32,
                w as i32,
                h as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&px)),
            );
            self.gl
                .tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
            self.gl
                .tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            self.gl
                .tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::REPEAT as i32);
            self.gl
                .tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::REPEAT as i32);
            self.gl.bind_texture(glow::TEXTURE_2D, None);
            Some(t)
        }
    }

    /// Every part a primitive draws: the list for an imported file, or the one
    /// mesh of a built-in shape with no maps.
    fn parts_for(
        &self,
        packed: u8,
    ) -> Vec<(
        &Mesh,
        Option<glow::Texture>,
        Option<glow::Texture>,
        Option<glow::Texture>,
        Option<glow::Texture>,
        Option<glow::Texture>,
        Option<crate::glb::Material>,
    )> {
        let shape = shapes::shape_of(packed);
        if shape == shapes::SHAPE_IMPORTED {
            self.imported
                .get(shapes::slot_of(packed))
                .map(|list| {
                    list.iter()
                        .map(|p| (&p.mesh, p.tex, p.nrm, p.mr, p.occl, p.emis, p.mat))
                        .collect()
                })
                .unwrap_or_default()
        } else {
            match self.mesh_for(packed) {
                Some(m) => vec![(m, None, None, None, None, None, None)],
                None => Vec::new(),
            }
        }
    }

    /// The mesh a primitive draws: a built-in shape, or the model in its slot.
    fn mesh_for(&self, packed: u8) -> Option<&Mesh> {
        let shape = shapes::shape_of(packed);
        if shape == shapes::SHAPE_IMPORTED {
            None
        } else if shape == shapes::SHAPE_LIBRARY {
            self.library.get(shapes::slot_of(packed))
        } else {
            self.meshes.get(shape as usize)
        }
    }

    pub fn resize(&mut self, width: i32, height: i32) {
        self.width = width.max(1);
        self.height = height.max(1);
        log::info!("window is {}x{}", self.width, self.height);
    }

    fn target_index(&mut self, width: i32, height: i32) -> usize {
        if let Some(i) = self
            .targets
            .iter()
            .position(|t| t.width == width && t.height == height)
        {
            return i;
        }
        if self.targets.len() >= 2 {
            self.targets.remove(0);
        }
        self.targets.push(create_target(&self.gl, width, height));
        self.targets.len() - 1
    }

    /// Draws the scene into a linear HDR target, then grades it into the bound
    /// framebuffer at `dst_w` x `dst_h`.
    /// Turn the fragile parts of the scene pass off: no shadow pass, no
    /// shadow map, and an empty contact-shadow table. Used when a frame has
    /// panicked and the frame is being retried rather than given up on.
    /// Which set this is: backdrop tone and floor style.
    /// Where the frame is drawn on screen: the preview box's bottom-left
    /// corner in GL coordinates, with the size passed to draw().
    pub fn set_origin(&mut self, x: i32, y: i32, screen_w: i32, screen_h: i32) {
        self.dst_origin = (x, y);
        self.screen = (screen_w, screen_h);
    }

    /// The end-pose markers on or off. The export draws with them off.
    /// The GL error the passes saw this frame, and zero after it is read.
    pub fn take_stage_error(&mut self) -> u32 {
        let e = self.stage_error;
        self.stage_error = 0;
        e
    }

    pub fn set_markers(&mut self, on: bool) {
        self.markers = on;
    }

    pub fn set_look(&mut self, backdrop: u8, floor: bool) {
        self.look_backdrop = backdrop;
        self.look_floor = floor;
    }

    pub fn set_safe(&mut self, on: bool) {
        self.safe = on;
    }

    pub fn draw(
        &mut self,
        camera: &Camera,
        cubes: &[Prim],
        selected: Option<usize>,
        vignette: f32,
        dst_w: i32,
        dst_h: i32,
        sun_dir: Vec3,
        warm: f32,
        lights: &[scene_format::Light],
    ) {
        let entered = FULL_DRAWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if entered < 3 {
            crate::early::mark(&format!(
                "full renderer draw #{}: objects {}, target {}x{}, camera eye {:?}, determinant {:.6}",
                entered + 1,
                cubes.len(),
                dst_w,
                dst_h,
                camera.eye().to_array(),
                camera.view_proj(1.0).determinant(),
            ));
        }
        let (dst_x, dst_y) = self.dst_origin;
        let dst_w = dst_w.max(1);
        let dst_h = dst_h.max(1);
        let ti = self.target_index(dst_w, dst_h);
        let (fbo, color_tex) = (self.targets[ti].fbo, self.targets[ti].color);
        unsafe {
            let gl = &self.gl;
            // ---- shadow pass (depth only, front faces pushed back)
            let light_vp = light_view_proj(cubes, sun_dir);
            let mut shadow_on = 0.0f32;
            if let Some(sh) = &self.shadow {
                if !self.safe {
                // The scene pass leaves the shadow map bound to unit 1, and its
                // depth texture is the attachment of this framebuffer. Drawing
                // into a framebuffer while a texture attached to it is bound to
                // a sampler is a feedback loop, and GL says so with
                // INVALID_OPERATION (0x502) on the draw. Unbind it first.
                gl.active_texture(glow::TEXTURE1);
                gl.bind_texture(glow::TEXTURE_2D, None);
                gl.active_texture(glow::TEXTURE0);
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(sh.fbo));
                gl.viewport(0, 0, sh.size, sh.size);
                gl.clear(glow::DEPTH_BUFFER_BIT);
                gl.enable(glow::POLYGON_OFFSET_FILL);
                gl.polygon_offset(2.0, 4.0);
                gl.use_program(Some(self.shadow_prog));
                gl.uniform_matrix_4_f32_slice(
                    gl.get_uniform_location(self.shadow_prog, "u_light_vp")
                        .as_ref(),
                    false,
                    &light_vp.to_cols_array(),
                );
                gl.bind_vertex_array(Some(self.ground.vao));
                gl.uniform_matrix_4_f32_slice(
                    gl.get_uniform_location(self.shadow_prog, "u_model")
                        .as_ref(),
                    false,
                    &Mat4::IDENTITY.to_cols_array(),
                );
                drew();
                gl.draw_elements(glow::TRIANGLES, self.ground.count, glow::UNSIGNED_SHORT, 0);
            {
                let e = gl.get_error();
                if e != 0 && self.stage_error == 0 {
                    log::warn!("gl error {:#x} at the ground draw", e);
                    self.stage_error = e;
                }
            }

                for _prim in cubes {
                    let (pos, _color, packed, yaw, scale) = (&_prim.pos, &_prim.color, &_prim.packed, &_prim.yaw, &_prim.scale);
                    for (m, _t, _n, _r, _o, _e, _mat) in self.parts_for(*packed) {
                    gl.bind_vertex_array(Some(m.vao));
                    let model = prim_model(*pos, *yaw, *scale);
                    gl.uniform_matrix_4_f32_slice(
                        gl.get_uniform_location(self.shadow_prog, "u_model")
                            .as_ref(),
                        false,
                        &model.to_cols_array(),
                    );
                    drew();
                    gl.draw_elements(glow::TRIANGLES, m.count, glow::UNSIGNED_SHORT, 0);
                    }
                }
                gl.bind_vertex_array(None);
                gl.disable(glow::POLYGON_OFFSET_FILL);
                shadow_on = 1.0;
                }
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.viewport(0, 0, dst_w, dst_h);
            // Alpha zero: the post pass treats it as "no geometry here" and
            // paints the sky instead.
            gl.clear_color(0.0, 0.0, 0.0, 0.0);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);

            let (back_h, back_z) = backdrop_tones(self.look_backdrop);
            gl.uniform_1_f32(
                gl.get_uniform_location(self.scene_prog, "u_grid_on").as_ref(),
                if self.look_floor { 1.0 } else { 0.0 },
            );
            let aspect = dst_w as f32 / dst_h as f32;
            let vp = camera.view_proj(aspect);
            let eye = camera.eye();

            gl.use_program(Some(self.scene_prog));
            gl.uniform_matrix_4_f32_slice(
                gl.get_uniform_location(self.scene_prog, "u_light_vp").as_ref(),
                false,
                &light_vp.to_cols_array(),
            );
            gl.uniform_1_f32(
                gl.get_uniform_location(self.scene_prog, "u_shadow_on").as_ref(),
                shadow_on,
            );
            if let Some(sh) = &self.shadow {
                gl.active_texture(glow::TEXTURE1);
                gl.bind_texture(glow::TEXTURE_2D, Some(sh.tex));
                gl.uniform_1_i32(
                    gl.get_uniform_location(self.scene_prog, "u_shadow").as_ref(),
                    1,
                );
                gl.active_texture(glow::TEXTURE0);
            }
            gl.uniform_matrix_4_f32_slice(
                gl.get_uniform_location(self.scene_prog, "u_viewproj").as_ref(),
                false,
                &vp.to_cols_array(),
            );
            gl.uniform_3_f32(
                gl.get_uniform_location(self.scene_prog, "u_cam").as_ref(),
                eye.x,
                eye.y,
                eye.z,
            );

            // Every map unit gets a complete 1x1 texture and every sampler is
            // told its unit before anything is drawn, so a shape with no maps
            // can never sample whatever was left bound on unit 0.
            for (unit, name) in [
                (3u32, "u_albedo"),
                (4, "u_normal"),
                (5, "u_mr"),
                (6, "u_occl"),
                (7, "u_emis"),
            ] {
                gl.active_texture(glow::TEXTURE0 + unit);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.white));
                gl.uniform_1_i32(
                    gl.get_uniform_location(self.scene_prog, name).as_ref(),
                    unit as i32,
                );
            }
            gl.active_texture(glow::TEXTURE0);
            let mut prim_table = [0.0f32; 96];
            let mut prim_count = 0i32;
            for _prim in cubes.iter().take(24) {
                let (pos, _color, _packed, _yaw, scale) = (&_prim.pos, &_prim.color, &_prim.packed, &_prim.yaw, &_prim.scale);
                let i = prim_count as usize * 4;
                prim_table[i] = pos.x;
                prim_table[i + 1] = pos.y;
                prim_table[i + 2] = pos.z;
                prim_table[i + 3] = shapes::HALF * 1.2 * scale;
                prim_count += 1;
            }
            if self.safe {
                prim_count = 0;
            }
            gl.uniform_1_i32(
                gl.get_uniform_location(self.scene_prog, "u_prim_count").as_ref(),
                prim_count,
            );
            gl.uniform_4_f32_slice(
                gl.get_uniform_location(self.scene_prog, "u_prim").as_ref(),
                &prim_table,
            );
            {
                let e = gl.get_error();
                if e != 0 && self.stage_error == 0 {
                    log::warn!("gl error {:#x} at the scene uniforms", e);
                    self.stage_error = e;
                }
            }
            gl.bind_vertex_array(Some(self.ground.vao));
            gl.uniform_matrix_4_f32_slice(
                gl.get_uniform_location(self.scene_prog, "u_model").as_ref(),
                false,
                &Mat4::IDENTITY.to_cols_array(),
            );
            gl.uniform_3_f32(
                gl.get_uniform_location(self.scene_prog, "u_base").as_ref(),
                0.1,
                0.1,
                0.1,
            );
            gl.uniform_1_f32(
                gl.get_uniform_location(self.scene_prog, "u_rough").as_ref(),
                0.7,
            );
            gl.uniform_1_f32(
                gl.get_uniform_location(self.scene_prog, "u_metal").as_ref(),
                0.0,
            );
            gl.uniform_1_f32(
                gl.get_uniform_location(self.scene_prog, "u_kind").as_ref(),
                1.0,
            );
            gl.uniform_3_f32(
                gl.get_uniform_location(self.scene_prog, "u_sun_dir").as_ref(),
                sun_dir.x,
                sun_dir.y,
                sun_dir.z,
            );
            gl.uniform_1_f32(
                gl.get_uniform_location(self.scene_prog, "u_warm").as_ref(),
                warm,
            );
            // The extra lights: four slots, unused ones at zero power, so the
            // shader's loop never reads a stale light from the frame before.
            for i in 0..4usize {
                let (dir, warm_l, power) = match lights.get(i) {
                    Some(l) => (
                        crate::gfx::sun_dir(l.az, l.el),
                        l.warm,
                        l.power,
                    ),
                    None => (Vec3::new(0.0, 1.0, 0.0), 0.0, 0.0),
                };
                gl.uniform_3_f32(
                    gl.get_uniform_location(self.scene_prog, &format!("u_light_dir[{}]", i)).as_ref(),
                    dir.x,
                    dir.y,
                    dir.z,
                );
                gl.uniform_1_f32(
                    gl.get_uniform_location(self.scene_prog, &format!("u_light_warm[{}]", i)).as_ref(),
                    warm_l,
                );
                gl.uniform_1_f32(
                    gl.get_uniform_location(self.scene_prog, &format!("u_light_power[{}]", i)).as_ref(),
                    power,
                );
            }
            drew();
            gl.draw_elements(glow::TRIANGLES, self.ground.count, glow::UNSIGNED_SHORT, 0);

            gl.uniform_1_f32(
                gl.get_uniform_location(self.scene_prog, "u_kind").as_ref(),
                0.0,
            );
            let mut prim_err: u32 = 0;
            for _prim in cubes {
                let (pos, color, packed, yaw, scale) = (&_prim.pos, &_prim.color, &_prim.packed, &_prim.yaw, &_prim.scale);
                let mut parts = self.parts_for(*packed);
                // Blended parts are drawn after the solid ones so a pane in
                // front of an object is seen through, not painted over.
                parts.sort_by(|a, b| {
                    let ba = a.6.map(|m| m.alpha_mode == 2).unwrap_or(false);
                    let bb = b.6.map(|m| m.alpha_mode == 2).unwrap_or(false);
                    ba.cmp(&bb)
                });
                for (m, tex, nrm, mr_tex, occl, emis, mat) in parts {
                // A little variation per object, from where it stands: two
                // chairs of the same material never come out of the same
                // factory, and an exactly repeated highlight is what makes a
                // scene read as a render rather than a room.
                let (rough0, metal) = shapes::material(shapes::material_of(*packed));
                let j = ((pos[0] * 12.9898 + pos[2] * 78.233).sin() * 43758.5453).fract();
                let mut rough = (rough0 * (0.92 + j.abs() * 0.16)).clamp(0.03, 1.0);
                let mut metal = metal;
                let mut base_col = *color;
                // A file that stated its own material is drawn from those
                // numbers; every other object keeps the preset.
                if let Some(mat) = mat {
                    rough = mat.roughness.clamp(0.03, 1.0);
                    metal = mat.metallic.clamp(0.0, 1.0);
                    base_col = Vec3::new(mat.base_color[0], mat.base_color[1], mat.base_color[2]);
                }
                gl.bind_vertex_array(Some(m.vao));
                let model = prim_model(*pos, *yaw, *scale);
                gl.uniform_matrix_4_f32_slice(
                    gl.get_uniform_location(self.scene_prog, "u_model").as_ref(),
                    false,
                    &model.to_cols_array(),
                );
                gl.uniform_3_f32(
                    gl.get_uniform_location(self.scene_prog, "u_base").as_ref(),
                    base_col.x,
                    base_col.y,
                    base_col.z,
                );
                gl.uniform_1_f32(
                    gl.get_uniform_location(self.scene_prog, "u_rough").as_ref(),
                    rough,
                );
                gl.uniform_1_f32(
                    gl.get_uniform_location(self.scene_prog, "u_metal").as_ref(),
                    metal,
                );
                // A model that brought an image draws it; every other object
                // takes the vertex-colour branch, exactly as before.
                gl.uniform_1_f32(
                    gl.get_uniform_location(self.scene_prog, "u_has_tex").as_ref(),
                    if tex.is_some() { 1.0 } else { 0.0 },
                );
                if let Some(t) = tex {
                    gl.uniform_1_i32(
                        gl.get_uniform_location(self.scene_prog, "u_albedo").as_ref(),
                        3,
                    );
                    gl.active_texture(glow::TEXTURE3);
                    gl.bind_texture(glow::TEXTURE_2D, Some(t));
                    gl.active_texture(glow::TEXTURE0);
                }
                gl.uniform_1_f32(
                    gl.get_uniform_location(self.scene_prog, "u_has_normal").as_ref(),
                    if nrm.is_some() { 1.0 } else { 0.0 },
                );
                if let Some(t) = nrm {
                    let scale = mat.map(|m| m.normal_scale).unwrap_or(1.0);
                    gl.uniform_1_i32(
                        gl.get_uniform_location(self.scene_prog, "u_normal").as_ref(),
                        4,
                    );
                    gl.uniform_1_f32(
                        gl.get_uniform_location(self.scene_prog, "u_normal_scale").as_ref(),
                        scale,
                    );
                    gl.active_texture(glow::TEXTURE4);
                    gl.bind_texture(glow::TEXTURE_2D, Some(t));
                    gl.active_texture(glow::TEXTURE0);
                }
                gl.uniform_1_f32(
                    gl.get_uniform_location(self.scene_prog, "u_has_mr").as_ref(),
                    if mr_tex.is_some() { 1.0 } else { 0.0 },
                );
                if let Some(t) = mr_tex {
                    gl.uniform_1_i32(
                        gl.get_uniform_location(self.scene_prog, "u_mr").as_ref(),
                        5,
                    );
                    gl.active_texture(glow::TEXTURE5);
                    gl.bind_texture(glow::TEXTURE_2D, Some(t));
                    gl.active_texture(glow::TEXTURE0);
                }
                gl.uniform_1_f32(
                    gl.get_uniform_location(self.scene_prog, "u_has_occl").as_ref(),
                    if occl.is_some() { 1.0 } else { 0.0 },
                );
                if let Some(t) = occl {
                    gl.uniform_1_i32(
                        gl.get_uniform_location(self.scene_prog, "u_occl").as_ref(),
                        6,
                    );
                    gl.active_texture(glow::TEXTURE6);
                    gl.bind_texture(glow::TEXTURE_2D, Some(t));
                    gl.active_texture(glow::TEXTURE0);
                }
                let e_col = mat.map(|m| m.emissive).unwrap_or([0.0, 0.0, 0.0]);
                gl.uniform_1_f32(
                    gl.get_uniform_location(self.scene_prog, "u_has_emis").as_ref(),
                    if emis.is_some() { 1.0 } else { 0.0 },
                );
                gl.uniform_3_f32(
                    gl.get_uniform_location(self.scene_prog, "u_emissive").as_ref(),
                    e_col[0],
                    e_col[1],
                    e_col[2],
                );
                if let Some(t) = emis {
                    gl.uniform_1_i32(
                        gl.get_uniform_location(self.scene_prog, "u_emis").as_ref(),
                        7,
                    );
                    gl.active_texture(glow::TEXTURE7);
                    gl.bind_texture(glow::TEXTURE_2D, Some(t));
                    gl.active_texture(glow::TEXTURE0);
                }
                let (alpha_mode, alpha_cutoff) = mat
                    .map(|m| (m.alpha_mode as f32, m.alpha_cutoff))
                    .unwrap_or((0.0, 0.5));
                let blended = alpha_mode > 1.5;
                if blended {
                    gl.enable(glow::BLEND);
                    gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
                    gl.depth_mask(false);
                }
                gl.uniform_1_f32(
                    gl.get_uniform_location(self.scene_prog, "u_alpha_mode").as_ref(),
                    if tex.is_some() { alpha_mode } else { 0.0 },
                );
                gl.uniform_1_f32(
                    gl.get_uniform_location(self.scene_prog, "u_alpha_cutoff").as_ref(),
                    alpha_cutoff,
                );
                drew();
                gl.draw_elements(glow::TRIANGLES, m.count, glow::UNSIGNED_SHORT, 0);
                {
                    let e = gl.get_error();
                    if e != 0 && prim_err == 0 {
                        log::warn!("gl error {:#x} at a primitive draw", e);
                        prim_err = e;
                    }
                }

                if blended {
                    gl.depth_mask(true);
                    gl.disable(glow::BLEND);
                }
                }
            }
            if prim_err != 0 && self.stage_error == 0 {
                self.stage_error = prim_err;
            }
            // Selection: the same primitive again, larger and brighter, so the
            // chosen primitive reads as chosen with no new geometry.
            if let Some(i) = selected {
                if let Some(_prim) = cubes.get(i) {
                    let (pos, color, packed, yaw, scale) = (&_prim.pos, &_prim.color, &_prim.packed, &_prim.yaw, &_prim.scale);
                    // A model whose file is gone has nothing to outline.
                    for (m, _t, _n, _r, _o, _e, _mat) in self.parts_for(*packed) {
                    gl.bind_vertex_array(Some(m.vao));
                    let model = prim_model(*pos, *yaw, *scale)
                        * Mat4::from_scale(Vec3::splat(1.34 / 1.2));
                    gl.uniform_matrix_4_f32_slice(
                        gl.get_uniform_location(self.scene_prog, "u_model").as_ref(),
                        false,
                        &model.to_cols_array(),
                    );
                    gl.uniform_3_f32(
                        gl.get_uniform_location(self.scene_prog, "u_base").as_ref(),
                        color.x * 0.5 + 0.5,
                        color.y * 0.5 + 0.5,
                        color.z * 0.5 + 0.5,
                    );
                    gl.uniform_1_f32(
                        gl.get_uniform_location(self.scene_prog, "u_rough").as_ref(),
                        0.12,
                    );
                    gl.uniform_1_f32(
                        gl.get_uniform_location(self.scene_prog, "u_metal").as_ref(),
                        0.5,
                    );
                    drew();
                    gl.draw_elements(glow::TRIANGLES, m.count, glow::UNSIGNED_SHORT, 0);
                    }
                }
            }
            // An object that moves says so without being selected: a flat
            // bright tile on the floor where it ends up. A tile rather than a
            // ghost of the object, so it cannot be mistaken for a second real
            // one, it casts no shadow, and it never reaches the export because
            // the export draws with markers off.
            if self.markers {
                for _prim in cubes {
                    if let Some(a) = _prim.anim {
                        for (m, _t, _n, _r, _o, _e, _mat) in self.parts_for(crate::shapes::pack(
                            crate::shapes::SHAPE_CUBE,
                            0,
                        )) {
                            gl.bind_vertex_array(Some(m.vao));
                            let model = Mat4::from_translation(Vec3::new(a.to.x, 0.03, a.to.z))
                                * Mat4::from_scale(Vec3::new(
                                    0.62 * _prim.scale,
                                    0.02,
                                    0.62 * _prim.scale,
                                ));
                            gl.uniform_matrix_4_f32_slice(
                                gl.get_uniform_location(self.scene_prog, "u_model").as_ref(),
                                false,
                                &model.to_cols_array(),
                            );
                            gl.uniform_3_f32(
                                gl.get_uniform_location(self.scene_prog, "u_base").as_ref(),
                                0.20,
                                0.62,
                                0.86,
                            );
                            gl.uniform_1_f32(
                                gl.get_uniform_location(self.scene_prog, "u_rough").as_ref(),
                                0.55,
                            );
                            gl.uniform_1_f32(
                                gl.get_uniform_location(self.scene_prog, "u_metal").as_ref(),
                                0.0,
                            );
                            gl.uniform_1_f32(
                                gl.get_uniform_location(self.scene_prog, "u_kind").as_ref(),
                                0.0,
                            );
                            for u in ["u_has_tex", "u_has_normal", "u_has_occl", "u_has_emis"] {
                                gl.uniform_1_f32(
                                    gl.get_uniform_location(self.scene_prog, u).as_ref(),
                                    0.0,
                                );
                            }
                            gl.uniform_3_f32(
                                gl.get_uniform_location(self.scene_prog, "u_emissive").as_ref(),
                                0.30,
                                0.95,
                                1.20,
                            );
                            drew();
                            gl.draw_elements(glow::TRIANGLES, m.count, glow::UNSIGNED_SHORT, 0);
                        }
                        // A thin line from where it stands to where it ends
                        // up. The tile alone is hidden the moment the end
                        // position sits behind the object or under the table;
                        // the line still says "this one moves, that way".
                        let from = Vec3::new(_prim.pos.x, 0.03, _prim.pos.z);
                        let to = Vec3::new(a.to.x, 0.03, a.to.z);
                        let d = to - from;
                        let len = d.length();
                        if len > 0.05 {
                            for (m, _t, _n, _r, _o, _e, _mat) in self.parts_for(
                                crate::shapes::pack(crate::shapes::SHAPE_CUBE, 0),
                            ) {
                                gl.bind_vertex_array(Some(m.vao));
                                let model = Mat4::from_translation(from + d * 0.5)
                                    * Mat4::from_rotation_y(d.x.atan2(d.z))
                                    * Mat4::from_scale(Vec3::new(0.05, 0.012, len));
                                gl.uniform_matrix_4_f32_slice(
                                    gl.get_uniform_location(self.scene_prog, "u_model").as_ref(),
                                    false,
                                    &model.to_cols_array(),
                                );
                                gl.uniform_3_f32(
                                    gl.get_uniform_location(self.scene_prog, "u_base").as_ref(),
                                    0.18,
                                    0.55,
                                    0.78,
                                );
                                gl.uniform_1_f32(
                                    gl.get_uniform_location(self.scene_prog, "u_rough").as_ref(),
                                    0.55,
                                );
                                gl.uniform_1_f32(
                                    gl.get_uniform_location(self.scene_prog, "u_metal").as_ref(),
                                    0.0,
                                );
                                gl.uniform_1_f32(
                                    gl.get_uniform_location(self.scene_prog, "u_kind").as_ref(),
                                    0.0,
                                );
                                for u in
                                    ["u_has_tex", "u_has_normal", "u_has_occl", "u_has_emis"]
                                {
                                    gl.uniform_1_f32(
                                        gl.get_uniform_location(self.scene_prog, u).as_ref(),
                                        0.0,
                                    );
                                }
                                gl.uniform_3_f32(
                                    gl.get_uniform_location(self.scene_prog, "u_emissive")
                                        .as_ref(),
                                    0.22,
                                    0.80,
                                    1.05,
                                );
                                drew();
                                gl.draw_elements(
                                    glow::TRIANGLES,
                                    m.count,
                                    glow::UNSIGNED_SHORT,
                                    0,
                                );
                            }
                        }
                    }
                }
            }
            gl.bind_vertex_array(None);

            // Which pass raised it. The error used to be read once, after both
            // passes had run, so "the scene pass failed" could have meant the
            // post pass and there was no way to tell from the record.
            let scene_err = gl.get_error();
            if scene_err != 0 {
                log::warn!("gl error {:#x} after the scene pass", scene_err);
                self.stage_error = scene_err;
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            // Outside the box is not the film: clear it so a smaller box never
            // shows the last frame's leftovers round its edges.
            let (sw, sh) = self.screen;
            if sw > 0 && sh > 0 {
                gl.viewport(0, 0, sw, sh);
                gl.clear_color(0.02, 0.02, 0.03, 1.0);
                gl.clear(glow::COLOR_BUFFER_BIT);
            }
            // The graded frame lands in the preview box, not the whole screen:
            // the box is the export's shape, so what he composes is what he
            // gets. With no box set it fills the framebuffer as before.
            gl.viewport(dst_x, dst_y, dst_w, dst_h);
            gl.disable(glow::DEPTH_TEST);
            gl.use_program(Some(self.post_prog));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(color_tex));
            gl.uniform_1_i32(
                gl.get_uniform_location(self.post_prog, "u_scene").as_ref(),
                0,
            );
            gl.uniform_matrix_4_f32_slice(
                gl.get_uniform_location(self.post_prog, "u_inv_vp").as_ref(),
                false,
                &vp.inverse().to_cols_array(),
            );
            let depth_tex = self.targets[ti].depth_tex;
            if let Some(dt) = depth_tex {
                gl.active_texture(glow::TEXTURE2);
                gl.bind_texture(glow::TEXTURE_2D, Some(dt));
                gl.uniform_1_i32(
                    gl.get_uniform_location(self.post_prog, "u_depth").as_ref(),
                    2,
                );
                gl.active_texture(glow::TEXTURE0);
            }
            gl.uniform_matrix_4_f32_slice(
                gl.get_uniform_location(self.post_prog, "u_vp").as_ref(),
                false,
                &vp.to_cols_array(),
            );
            gl.uniform_1_f32(
                gl.get_uniform_location(self.post_prog, "u_ao").as_ref(),
                if depth_tex.is_some() { 0.8 } else { 0.0 },
            );
            gl.uniform_3_f32(
                gl.get_uniform_location(self.post_prog, "u_cam").as_ref(),
                eye.x,
                eye.y,
                eye.z,
            );
            let sun = Vec3::new(SUN_DIR[0], SUN_DIR[1], SUN_DIR[2]).normalize();
            gl.uniform_3_f32(
                gl.get_uniform_location(self.post_prog, "u_sun").as_ref(),
                sun.x,
                sun.y,
                sun.z,
            );
            gl.uniform_2_f32(
                gl.get_uniform_location(self.post_prog, "u_res").as_ref(),
                dst_w as f32,
                dst_h as f32,
            );
            gl.uniform_1_f32(
                gl.get_uniform_location(self.post_prog, "u_exposure").as_ref(),
                1.0,
            );
            gl.uniform_1_f32(
                gl.get_uniform_location(self.post_prog, "u_punch").as_ref(),
                1.0,
            );
            gl.uniform_1_f32(
                gl.get_uniform_location(self.post_prog, "u_sat").as_ref(),
                1.0,
            );
            gl.uniform_3_f32(
                gl.get_uniform_location(self.post_prog, "u_back_horizon").as_ref(),
                back_h[0],
                back_h[1],
                back_h[2],
            );
            gl.uniform_3_f32(
                gl.get_uniform_location(self.post_prog, "u_back_zenith").as_ref(),
                back_z[0],
                back_z[1],
                back_z[2],
            );
            gl.uniform_1_f32(
                gl.get_uniform_location(self.post_prog, "u_vignette").as_ref(),
                vignette,
            );
            gl.bind_vertex_array(Some(self.empty_vao));
            drew();
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_vertex_array(None);
            let post_err = gl.get_error();
            if post_err != 0 {
                log::warn!("gl error {:#x} after the post pass", post_err);
                self.stage_error = post_err;
            }
            gl.enable(glow::DEPTH_TEST);
        }
    }

    /// Draws UI quads. `verts` is a flat list of 9-float vertices, 6 per quad.
    pub fn draw_ui(&mut self, verts: &[f32], progress: f32) {
        if verts.is_empty() {
            let n = UI_EMPTY.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if n < 3 {
                crate::early::mark("draw_ui returned early: no vertices to draw");
            }
            return;
        }
        unsafe {
            let gl = &self.gl;
            gl.disable(glow::DEPTH_TEST);
            gl.enable(glow::BLEND);
            gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
            gl.use_program(Some(self.ui_prog));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.ui_atlas));
            gl.uniform_1_i32(gl.get_uniform_location(self.ui_prog, "u_atlas").as_ref(), 0);
            gl.uniform_2_f32(
                gl.get_uniform_location(self.ui_prog, "u_res").as_ref(),
                self.width as f32,
                self.height as f32,
            );
            gl.uniform_1_f32(
                gl.get_uniform_location(self.ui_prog, "u_progress").as_ref(),
                progress,
            );
            gl.bind_vertex_array(Some(self.ui_vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.ui_vbo));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytemuck::cast_slice(verts), glow::DYNAMIC_DRAW);
            drew();
            gl.draw_arrays(glow::TRIANGLES, 0, (verts.len() / 11) as i32);
            gl.bind_vertex_array(None);
            gl.disable(glow::BLEND);
            gl.enable(glow::DEPTH_TEST);
        }
    }
}

fn create_target(gl: &glow::Context, width: i32, height: i32) -> Target {
    unsafe {
        let fbo = gl.create_framebuffer().expect("fbo");
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
        let color = gl.create_texture().expect("tex");
        gl.bind_texture(glow::TEXTURE_2D, Some(color));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA16F as i32,
            width,
            height,
            0,
            glow::RGBA,
            glow::HALF_FLOAT,
            glow::PixelUnpackData::Slice(None),
        );
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
        gl.framebuffer_texture_2d(
            glow::FRAMEBUFFER,
            glow::COLOR_ATTACHMENT0,
            glow::TEXTURE_2D,
            Some(color),
            0,
        );
        // Depth as a texture first: ambient occlusion needs to read it.
        // If the driver will not complete a framebuffer with it, drop to a
        // renderbuffer and turn occlusion off rather than fail.
        let mut depth_tex = None;
        if let Ok(tex) = gl.create_texture() {
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::DEPTH_COMPONENT24 as i32,
                width,
                height,
                0,
                glow::DEPTH_COMPONENT,
                glow::UNSIGNED_INT,
                glow::PixelUnpackData::Slice(None),
            );
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::NEAREST as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::DEPTH_ATTACHMENT,
                glow::TEXTURE_2D,
                Some(tex),
                0,
            );
            if gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE {
                depth_tex = Some(tex);
            } else {
                gl.framebuffer_texture_2d(
                    glow::FRAMEBUFFER,
                    glow::DEPTH_ATTACHMENT,
                    glow::TEXTURE_2D,
                    None,
                    0,
                );
                gl.delete_texture(tex);
                log::info!("depth texture incomplete, ambient occlusion off");
            }
        }
        let depth = gl.create_renderbuffer().expect("rb");
        if depth_tex.is_none() {
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(depth));
            gl.renderbuffer_storage(glow::RENDERBUFFER, glow::DEPTH_COMPONENT24, width, height);
            gl.framebuffer_renderbuffer(
                glow::FRAMEBUFFER,
                glow::DEPTH_ATTACHMENT,
                glow::RENDERBUFFER,
                Some(depth),
            );
        }
        let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
        if status != glow::FRAMEBUFFER_COMPLETE {
            log::warn!("HDR target incomplete ({}), falling back to RGBA8", status);
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                width,
                height,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
        }
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        Target {
            fbo,
            color,
            depth,
            depth_tex,
            width,
            height,
        }
    }
}

/// The backdrop tones, horizon and zenith, in display values: what the wall
/// behind the set is lit to. 0 is the studio tone the app has always had.
pub fn backdrop_tones(which: u8) -> ([f32; 3], [f32; 3]) {
    match which {
        1 => ([0.430, 0.395, 0.350], [0.150, 0.130, 0.115]), // warm plaster
        2 => ([0.300, 0.360, 0.440], [0.085, 0.115, 0.170]), // cool grey
        3 => ([0.030, 0.032, 0.038], [0.008, 0.008, 0.012]), // near black
        _ => ([0.340, 0.355, 0.385], [0.105, 0.115, 0.140]), // studio
    }
}

/// Direction toward the sun. Low enough that shadows fall across the ground
/// instead of hiding under the object that casts them. SCENE_FS carries the
/// same vector in l_dir(); the two must stay equal.
pub const SUN_DIR: [f32; 3] = [-0.55, 0.62, 0.55];

/// The shadow frustum, fitted to what is actually in the scene.
///
/// A fixed extent spreads the map over ground nobody is looking at, so a big
/// object gets few texels and its shadow edge steps. Fitting the extent to the
/// scene bounds keeps the texel density up wherever the objects are.
/// The sun's direction from an azimuth and an elevation in radians.
pub fn sun_dir(az: f32, el: f32) -> Vec3 {
    Vec3::new(el.cos() * az.sin(), el.sin(), el.cos() * az.cos()).normalize()
}

fn light_view_proj(cubes: &[Prim], dir: Vec3) -> Mat4 {
    let dir = dir.normalize();
    let eye = dir * 30.0;
    let mut reach: f32 = 3.0;
    for _prim in cubes {
        let (pos, _color, _packed, _yaw, scale) = (&_prim.pos, &_prim.color, &_prim.packed, &_prim.yaw, &_prim.scale);
        let r = pos.x.abs().max(pos.z.abs()) + shapes::HALF * 1.2 * scale + 0.5;
        reach = reach.max(r);
    }
    let extent = reach.min(18.0).max(3.0);
    Mat4::orthographic_rh_gl(-extent, extent, -extent, extent, 1.0, 70.0)
        * Mat4::look_at_rh(eye, Vec3::ZERO, Vec3::Y)
}

fn create_shadow(gl: &glow::Context, size: i32) -> Option<Shadow> {
    unsafe {
        let fbo = gl.create_framebuffer().ok()?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
        let tex = gl.create_texture().ok()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::DEPTH_COMPONENT24 as i32,
            size,
            size,
            0,
            glow::DEPTH_COMPONENT,
            glow::UNSIGNED_INT,
            glow::PixelUnpackData::Slice(None),
        );
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_COMPARE_MODE,
            glow::COMPARE_REF_TO_TEXTURE as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_COMPARE_FUNC,
            glow::LEQUAL as i32,
        );
        gl.framebuffer_texture_2d(
            glow::FRAMEBUFFER,
            glow::DEPTH_ATTACHMENT,
            glow::TEXTURE_2D,
            Some(tex),
            0,
        );
        // glDrawBuffer does not exist in OpenGL ES at all, and glow's loader
        // panics on a function the driver never provided: "called glDrawBuffer
        // but it was not loaded". That panic was the whole reason the phone has
        // been running the fallback renderer. ES 3 has glDrawBuffers, plural,
        // and that is what this needs: one colour attachment, none.
        gl.draw_buffers(&[glow::NONE]);
        gl.read_buffer(glow::NONE);
        let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        if status != glow::FRAMEBUFFER_COMPLETE {
            log::warn!("shadow target incomplete ({}), shadows off", status);
            return None;
        }
        log::info!("shadow map {}x{} ready", size, size);
        Some(Shadow { fbo, tex, size })
    }
}
