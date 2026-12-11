//! The demo scene: ready-made models that ship inside the app, so the first
//! thing a person sees is something real rather than an empty grid.
//!
//! They are the Khronos glTF sample assets, bundled at 1024-pixel textures so
//! the whole scene fits a phone's memory. The credit lines below are shown on
//! the screen the demo is opened from, in the words that were approved.

pub struct DemoModel {
    pub name: &'static str,
    pub bytes: &'static [u8],
    /// Where it stands, how far it is turned, and how big it is in scene units.
    pub at: [f32; 3],
    pub yaw: f32,
    pub scale: f32,
}

pub const MODELS: [DemoModel; 2] = [
    DemoModel {
        name: "Duck",
        bytes: include_bytes!("../assets/demo-duck.glb"),
        at: [-0.70, 0.0, 0.10],
        yaw: 0.55,
        scale: 0.60,
    },
    DemoModel {
        name: "CesiumMilkTruck",
        bytes: include_bytes!("../assets/demo-truck.glb"),
        at: [0.70, 0.0, -0.25],
        yaw: -0.55,
        scale: 0.30,
    },
];

/// The credit lines, exactly as approved.
pub const CREDITS: [&str; 2] = [
    "MODELS FROM THE KHRONOS GLTF SAMPLE ASSETS.",
    "DUCK: SCEA, CC BY 4.0. MILK TRUCK: CESIUM, CC BY 4.0.",
];

/// How the demo frames itself: pitch, distance, target height, yaw. Closer and
/// lower than the app's default pose, so the models read as objects on the
/// floor rather than small things in space.
pub const CAMERA: [f32; 4] = [0.20, 3.30, 0.38, 0.48];
