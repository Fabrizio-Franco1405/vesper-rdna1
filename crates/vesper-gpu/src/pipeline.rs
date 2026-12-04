//! Pipeline states. Both descriptions start as on PC: the root signature,
//! then the shader stages (five for graphics, one for compute); streams
//! carry the rest of the graphics state as subobjects of the standard
//! types.
//!
//! Host pipelines are made on a pipeline's first draw, not at creation:
//! The title creates some 60,000 pipelines in its first 20
//! seconds and draws with a few dozen (decision 0007, step 3). Shader
//! containers are shared by content hash and translated once, on first
//! use (decision 0003).
//!
//! shortcut: only vertex plus pixel pipelines from streams and compute
//! pipelines get host pipelines; mesh, tessellation and geometry stages,
//! and the plain graphics description, keep their containers only. The 32-byte
//! packet after the header stays zero: titles only copy it inline, which
//! our null command-list limits keep from running.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::collections::HashMap;
use std::mem::offset_of;
use std::sync::{Arc, Mutex, OnceLock};

use crate::object::{self, E_INVALIDARG, HRESULT, Iid, Object, PIPELINE, Table, This, guid};
use crate::resource::PAGEABLE_IIDS;

const PIPELINE_IIDS: [Iid; 4] = [
    guid(
        0x765a30f3,
        0xf624,
        0x4c6f,
        [0xa8, 0x28, 0xac, 0xe9, 0x48, 0x62, 0x24, 0x45],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
pub(crate) struct Bytecode {
    code: *const u8,
    size: usize,
}

#[repr(C)]
pub(crate) struct GraphicsHead {
    root: This,
    /// Vertex, pixel, domain, hull, geometry.
    stages: [Bytecode; 5],
}

#[repr(C)]
pub(crate) struct ComputeHead {
    root: This,
    stage: Bytecode,
}

/// A shader container a title passed, shared by every pipeline with the
/// same bytes.
pub(crate) struct Shader {
    pub(crate) stage: &'static str,
    /// The first 8 bytes of its BLAKE3, as logged.
    pub(crate) hash: String,
    pub(crate) container: Vec<u8>,
    /// Its part in the stand-in for the indirect light.
    #[cfg(windows)]
    pub(crate) ambient: Option<crate::ambient::Role>,
    /// Its part in the light probe (`crate::lightprobe`).
    #[cfg(windows)]
    pub(crate) probe: Option<crate::lightprobe::Role>,
    /// Whether it is one of the compute programs that only make the structure
    /// builder's input geometry ([`bvh_input`]).
    #[cfg(windows)]
    pub(crate) bvh_input: bool,
    /// A pixel program of the title's decoration bake ([`bakes`]).
    #[cfg(windows)]
    pub(crate) bakes: bool,
    /// `PS_CalculateExposure` pixel shader (exposure metering / adaptation output).
    #[cfg(windows)]
    pub(crate) is_exposure: bool,
    /// `CS_UpdateHistory` final reflection history compute shader.
    #[cfg(windows)]
    pub(crate) reflect_history: bool,
    /// HDR/TAA/Bloom/Volumetric compute pass needing NaN/Inf/firefly scrub.
    #[cfg(windows)]
    pub(crate) hdr_scrub: Option<crate::ambient::HdrRole>,
    /// Whether this compute shader is a stage of the ray-tracing structure builder.
    #[cfg(windows)]
    builder: bool,
    /// Classification for ray-only compute dispatch skipping ([`for_rays`]).
    #[cfg(windows)]
    rt_only: RayOnly,
    #[cfg(windows)]
    translated: OnceLock<Option<Translated>>,
}

impl Drop for Shader {
    fn drop(&mut self) {
        KEPT[0].fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
        KEPT[1].fetch_sub(self.container.len() as u64, std::sync::atomic::Ordering::Relaxed);
        #[cfg(windows)]
        if let Some(Some(t)) = self.translated.get() {
            KEPT[2].fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
            KEPT[3].fetch_sub(t.host.dxil.len() as u64, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

impl std::fmt::Debug for Shader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.stage, self.hash)
    }
}

/// Live containers seen, by full content hash (held weakly so released
/// pipelines free their raw containers and translated DXIL instead of pinning
/// them forever).
static SHADERS: Mutex<Option<HashMap<[u8; 32], std::sync::Weak<Shader>>>> = Mutex::new(None);

/// For the memory lines: live containers kept and their bytes, live
/// translations kept and the bytes of their host code.
static KEPT: [std::sync::atomic::AtomicU64; 4] = [const { std::sync::atomic::AtomicU64::new(0) }; 4];

/// What the shader table and the pipeline library keep in memory:
/// containers and their bytes, translations and their bytes, the bytes of
/// the library's file (kept whole while the library lives) and what its
/// last save wrote.
#[cfg(windows)]
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
pub(crate) fn kept() -> [u64; 7] {
    use std::sync::atomic::Ordering::Relaxed;
    [
        KEPT[0].load(Relaxed),
        KEPT[1].load(Relaxed),
        KEPT[2].load(Relaxed),
        KEPT[3].load(Relaxed),
        library::BLOB.load(Relaxed),
        library::SAVED.load(Relaxed),
        library::TRIMMED_BYTES.load(Relaxed),
    ]
}

/// The shared container for `bytes`.
fn shader(stage: &'static str, bytes: &[u8]) -> Arc<Shader> {
    let full = blake3::hash(bytes);
    let mut shaders = SHADERS.lock().unwrap_or_else(|e| e.into_inner());
    let map = shaders.get_or_insert_with(HashMap::new);
    if let Some(existing) = map.get(full.as_bytes()).and_then(std::sync::Weak::upgrade) {
        return existing;
    }
    KEPT[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    KEPT[1].fetch_add(bytes.len() as u64, std::sync::atomic::Ordering::Relaxed);
    let hash = full.to_hex()[..16].to_owned();
    let arc = Arc::new(Shader {
        stage,
        #[cfg(windows)]
        bvh_input: stage == "compute" && bvh_input(&hash),
        #[cfg(windows)]
        bakes: stage == "pixel" && (bakes_by_name(bytes) || BAKE_PIXEL_SHADERS.contains(&hash.as_str())),
        #[cfg(windows)]
        is_exposure: stage == "pixel" && is_exposure(bytes),
        #[cfg(windows)]
        reflect_history: stage == "compute" && crate::ambient::is_reflect_history(bytes),
        #[cfg(windows)]
        hdr_scrub: (stage == "compute").then(|| crate::ambient::hdr_role(bytes)).flatten(),
        #[cfg(windows)]
        builder: stage == "compute" && is_builder_shader(bytes),
        #[cfg(windows)]
        rt_only: if stage == "compute" { for_rays(bytes) } else { RayOnly::No },
        hash,
        container: bytes.to_vec(),
        #[cfg(windows)]
        ambient: (stage == "compute").then(|| crate::ambient::role(bytes)).flatten(),
        #[cfg(windows)]
        probe: crate::lightprobe::on().then(|| crate::lightprobe::role(bytes)).flatten(),
        #[cfg(windows)]
        translated: OnceLock::new(),
    });
    map.insert(*full.as_bytes(), Arc::downgrade(&arc));
    arc
}

/// A translated shader and the console resources its code reads.
#[cfg(windows)]
pub(crate) struct Translated {
    pub(crate) host: vesper_shader::emit::HostShader,
    /// A compute program's threads in a group.
    pub(crate) threads: Option<[u32; 3]>,
    pub(crate) used: Vec<vesper_shader::UsedResource>,
    pub(crate) tables: crate::draw::TablePlan,
    /// Whether the shader's code can store to buffer memory ([`stores`]);
    /// true when its code is not known.
    pub(crate) stores: bool,
    /// Whether it can store through raw addresses ([`stores_by_address`]).
    pub(crate) stores_by_address: bool,
    /// Whether it stores through a view it picks from the heap by an index,
    /// once asked (`crate::picked`).
    pub(crate) picks: std::sync::atomic::AtomicU8,
}

#[cfg(windows)]
impl Shader {
    /// The translation, made on first use; a shader that does not
    /// translate is logged once.
    pub(crate) fn translated(&self) -> Option<&Translated> {
        self.translated
            .get_or_init(|| {
                let done = {
                    let _translation = crate::timeline::span("pipeline: translate a shader");
                    translate(&self.container)
                };
                // `VESPER_SHADER_SAVE=<dir>`: each shader as the title gave it (`.cdxil`) and as
                // translated (`.dxil`), by the hash crash reports name it with
                if let Some(dir) = std::env::var_os("VESPER_SHADER_SAVE") {
                    let dir = std::path::PathBuf::from(dir);
                    let _ = std::fs::create_dir_all(&dir);
                    let stem = format!("{}.{}", self.hash, self.stage);
                    let _ = std::fs::write(dir.join(format!("{stem}.cdxil")), &self.container);
                    if let Ok(t) = &done {
                        let _ = std::fs::write(dir.join(format!("{stem}.dxil")), &t.host.dxil);
                    }
                }
                if let Ok(t) = &done {
                    KEPT[2].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    KEPT[3].fetch_add(t.host.dxil.len() as u64, std::sync::atomic::Ordering::Relaxed);
                }
                match &done {
                    Ok(t) => tracing::info!(
                        stage = self.stage,
                        hash = %self.hash,
                        user_data = t.host.user_data.len(),
                        samplers = t.host.samplers.len(),
                        "shader translated"
                    ),
                    Err(e) => tracing::warn!(
                        stage = self.stage,
                        hash = %self.hash,
                        error = %e,
                        "shader does not translate; its pipelines' draws are dropped"
                    ),
                }
                done.ok()
            })
            .as_ref()
    }
}

#[cfg(windows)]
impl Shader {
    /// The console programs of the container; `None` if they are not known.
    pub(crate) fn programs(&self) -> Option<Vec<vesper_shader::NativeProgram>> {
        use vesper_shader::{Container, FourCC};
        let c = Container::parse(&self.container).ok()?;
        let part = c.part(FourCC::DXIL).or(c.part(FourCC::ACCC))?;
        vesper_shader::native_programs(part.data).ok()
    }
}

#[cfg(windows)]
fn translate(container: &[u8]) -> Result<Translated, String> {
    use vesper_shader::{Container, FourCC, HwStage};
    // The translation depends on it (a view index past a capped heap).
    crate::descriptor::host::probe_view_limit();
    let c = Container::parse(container).map_err(|e| e.to_string())?;
    let programs = match c.part(FourCC::DXIL).or(c.part(FourCC::ACCC)) {
        Some(part) => vesper_shader::native_programs(part.data).map_err(|e| e.to_string())?,
        None => Vec::new(),
    };
    let host = crate::shader_cache::host_shader(container)?;
    let stores = programs.is_empty() || programs.iter().any(stores);
    let threads = programs.iter().find_map(|p| match &p.io {
        vesper_shader::native::StageIo::Cs(cs) if cs.threads.iter().all(|&n| n > 0) => Some(cs.threads),
        _ => None,
    });
    let stores_by_address = programs.is_empty() || programs.iter().any(stores_by_address);
    let used = programs
        .into_iter()
        .find(|p| {
            matches!(
                p.stage,
                HwStage::Vs | HwStage::Ps | HwStage::Ms | HwStage::Cs
            )
        })
        .map(|p| p.used)
        .unwrap_or_default();
    let tables = crate::draw::TablePlan::new(&used, &host.root_indexed_views, &host.half_views);
    Ok(Translated {
        host,
        threads,
        used,
        tables,
        stores,
        stores_by_address,
        picks: Default::default(),
    })
}

/// The compute pipelines of the console's ray-tracing structure builder
/// (`XboxBvhBuilder.dll`; its programs are the ones with a spilled
/// user-data table) run **all or none**. Its stages feed each other
/// through memory: a stage that runs on what a dropped stage never wrote
/// computes its store offsets from garbage. The structures lie in plain
/// title memory, between the title's own objects, and a root view has no
/// size, so those stores land on the neighbours (run 98, with 14 of 35
/// stages translated: the title died within a second of the first builder
/// submission, on pointers that had become bounding-box bit patterns).
///
/// So a builder dispatch runs only while every builder pipeline the title
/// has created has a host pipeline; the first builder dispatch makes them
/// all on the spot instead of over the next frames (a stage "still being
/// made" would be a dropped stage). While one cannot be made the builder
/// is off; it is looked at again when the title creates another. A stage
/// that could not be bound stops the stages after it for the rest of that
/// frame and the next ([`builder_rests`]); it turned the builder off for the
/// rest of the run at first.
///
/// shortcut: and only with `VESPER_BVH_BUILDER=1`, until a run has shown
/// the whole builder and the host side of title memory by address
/// (`memory.rs`) working on a card; nothing reads the structures before
/// the programs that walk them translate.
#[cfg(windows)]
struct Builder {
    pipelines: Vec<Arc<make::Pending>>,
    /// Every one of `pipelines` has a host pipeline.
    whole: bool,
    /// One could not be made, of so many (0: none).
    off: usize,
    /// No stage runs before this frame.
    rests: u64,
}

#[cfg(windows)]
const BUILDER_OFF: u8 = 0;
#[cfg(windows)]
const BUILDER_PENDING: u8 = 1;
#[cfg(windows)]
const BUILDER_WHOLE: u8 = 2;

/// Lock-free mirror of [`BUILDER`]'s build state (`BUILDER_OFF`, `BUILDER_PENDING`,
/// `BUILDER_WHOLE`), updated under [`BUILDER`] on every state transition.
#[cfg(windows)]
static BUILDER_STATE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(BUILDER_OFF);

/// Lock-free mirror of [`Builder::rests`], updated under [`BUILDER`].
#[cfg(windows)]
static BUILDER_RESTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(windows)]
static BUILDER: Mutex<Builder> = Mutex::new(Builder {
    pipelines: Vec::new(),
    whole: false,
    off: 0,
    rests: 0,
});

/// Whether compute shader `bytes` is a stage of the structure builder.
#[cfg(windows)]
fn is_builder_shader(bytes: &[u8]) -> bool {
    use vesper_shader::{Container, FourCC};
    let Ok(c) = Container::parse(bytes) else {
        return false;
    };
    c.part(FourCC::DXIL)
        .and_then(|part| vesper_shader::native_programs(part.data).ok())
        .is_some_and(|programs| programs.iter().any(vesper_shader::spill::is_spilled))
}

/// Whether `shaders` are a pipeline of the structure builder.
#[cfg(windows)]
fn of_builder(shaders: &[Arc<Shader>]) -> bool {
    let [shader] = shaders else { return false };
    shader.stage == "compute" && shader.builder
}

/// The title's compute programs that skin, deform or unpack geometry for
/// the ray-tracing structures only, by container hash (the 41 programs of
/// that library in its shader archive): what they write is read by the
/// structure builder's stages and by nothing else a frame runs.
#[cfg(windows)]
const BVH_INPUTS: [&str; 41] = [
    "023439f44041b689",
    "1a77e876755eff12",
    "207bf7d2f14a87e6",
    "2cb480030989538a",
    "3cf39f4495b908d0",
    "409e2cddc90b6d0d",
    "4518151afe8c6c09",
    "60b09004fef7f2f1",
    "64fe9fa3cb71d57f",
    "6b39336022e5e663",
    "71ab19b0a4669299",
    "75bd00da58a1615c",
    "77edaab306206e9a",
    "81dc252c4d183e30",
    "822e62ded676ef45",
    "827b309e779552d7",
    "82a2ad6d07417d36",
    "878933b499cfa14d",
    "8f9eb68d0c6dd5cf",
    "904e7a51e3fab26c",
    "90a0692af4320129",
    "952fd529dd779b27",
    "96d1ef386a0ddcfb",
    "9db486cee396e315",
    "9ffcaff533995118",
    "a567b9ef845fb680",
    "aff8936db59182b7",
    "b5a672a450b321e2",
    "b8e420aac4197681",
    "c7213dc64c67638b",
    "c7aef9c89f12051f",
    "c968414adaaeb93d",
    "ca2c77616107b128",
    "cb90a66c7fe122aa",
    "cd34b8dd52ee5c0c",
    "ced45910ad577dcb",
    "d28b4922384831fe",
    "d3022ba8427bc72c",
    "dd24ff46af3ae6ee",
    "e06a21f3cea46973",
    "f16876929fa64f9f",
];

/// Whether `hash` is one of the 41 compute programs that only feed the
/// ray-tracing structure builder.
#[cfg(windows)]
pub(crate) fn bvh_input(hash: &str) -> bool {
    BVH_INPUTS.contains(&hash)
        || matches!(hash, "7a071f906f98311b" | "919bafe017d59512" | "9c15f00bc28065f6")
}

/// `VESPER_BVH_INPUT_SKIP`: a dispatch of a [`bvh_input`] program is
/// dropped while the structure builder does not run ([`builder_runs`]):
/// its output would only be read by the builder. On by default; `0` turns
/// it off; also a live switch of `VESPER_AB`.
#[cfg(windows)]
pub(crate) fn bvh_input_skipped(this: This) -> bool {
    if this.is_null() || !crate::toggled!("VESPER_BVH_INPUT_SKIP") || builder_runs() {
        return false;
    }
    pipeline(this).shaders.iter().any(|s| s.bvh_input)
}

/// What a compute pipeline does only for rays ([`for_rays`]).
#[cfg(windows)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RayOnly {
    No,
    Skin,
    HairVb,
    Resolve,
    Activate,
    Trace,
    ShadowMask,
    /// Not for rays: the light in the water's volume, in tiles
    /// (`CS_TransmissionVolumetrics_Tiled` and `_Tiled_LocalLights`), kept ON
    /// on RDNA 4 Wave64 ([`ray_only_skipped`]).
    WaterLight,
}

/// Classifies a compute shader container by its entry-point name for ray-only
/// dispatch skipping while the structure builder does not run.
#[cfg(windows)]
fn for_rays(bytes: &[u8]) -> RayOnly {
    let has = |name: &[u8]| bytes.windows(name.len()).any(|w| w == name);
    if has(b"CSComputeSkinning") {
        RayOnly::Skin
    } else if has(b"CSGenerateHairVB") {
        RayOnly::HairVb
    } else if has(b"CS_RaytracingResolve") {
        RayOnly::Resolve
    } else if has(b"CS_ScreenProbes_ActivateRays") {
        RayOnly::Activate
    } else if (has(b"CS_ScreenProbes_TraceRays") && has(b"_BVH"))
        || (has(b"CS_RaytraceVBuffer") && !has(b"Voxels") && !has(b"Fallback"))
    {
        RayOnly::Trace
    } else if has(b"CS_GenerateShadowMasks_Raytraced")
        || has(b"CS_RTShadowTrace")
        || has(b"CS_RaytraceShadows")
    {
        RayOnly::ShadowMask
    } else if has(b"CS_TransmissionVolumetrics_Tiled_") {
        RayOnly::WaterLight
    } else {
        RayOnly::No
    }
}

/// Whether a dispatch of `this` is skipped because it only serves rays
/// while the structure builder is off ([`builder_runs`]) and
/// `VESPER_BVH_INPUT_SKIP` is enabled.
///
/// Visual safety guards:
/// - `CSGenerateHairVB` stays ON by default (`VESPER_RT_HAIR_VB=0` to skip),
///   because `CS_GenerateShadowMasks_HairOnly` reads it for character hair sun shadows.
/// - `CS_TransmissionVolumetrics_Tiled_*` stays ON on RDNA 4 Wave64 (and by default
///   on Wave32 unless `VESPER_WATER_LIGHT=0`).
/// - `*_Voxels` and `*_Fallback` variants are preserved (`RayOnly::No`).
/// - `ShadowMask` is opt-in only (`VESPER_SKIP_RT_SHADOW=1`).
#[cfg(windows)]
pub(crate) fn ray_only_skipped(this: This) -> bool {
    fn env_on(switch: &str) -> bool {
        std::env::var_os(switch).is_some_and(|v| v == "1")
    }
    static SKIN: OnceLock<bool> = OnceLock::new();
    static HAIR_VB: OnceLock<bool> = OnceLock::new();
    static RESOLVE: OnceLock<bool> = OnceLock::new();
    static ACTIVATE: OnceLock<bool> = OnceLock::new();
    static TRACE: OnceLock<bool> = OnceLock::new();
    static SHADOW: OnceLock<bool> = OnceLock::new();
    static WATER: OnceLock<bool> = OnceLock::new();
    if this.is_null() {
        return false;
    }
    let skip_ray_work = || crate::toggled!("VESPER_BVH_INPUT_SKIP") && !builder_runs();
    match pipeline(this).rt_only {
        RayOnly::No => false,
        RayOnly::Skin => skip_ray_work() && !*SKIN.get_or_init(|| env_on("VESPER_RT_SKIN")),
        RayOnly::HairVb => {
            !builder_runs()
                && *HAIR_VB.get_or_init(|| std::env::var_os("VESPER_RT_HAIR_VB").is_some_and(|v| v == "0"))
        }
        RayOnly::Resolve => skip_ray_work() && !*RESOLVE.get_or_init(|| env_on("VESPER_RT_RESOLVE")),
        RayOnly::Activate => skip_ray_work() && !*ACTIVATE.get_or_init(|| env_on("VESPER_ACTIVATE_RAYS")),
        RayOnly::Trace => skip_ray_work() && !*TRACE.get_or_init(|| env_on("VESPER_RT_TRACE")),
        RayOnly::ShadowMask => {
            skip_ray_work()
                && *SHADOW.get_or_init(|| env_on("VESPER_SKIP_RT_SHADOW") && !env_on("VESPER_RT_SHADOW"))
        }
        RayOnly::WaterLight => *WATER.get_or_init(|| {
            vesper_shader::emit::host_settings()[0] == 32
                && std::env::var_os("VESPER_WATER_LIGHT").is_some_and(|v| v == "0")
        }),
    }
}

/// The legacy four pixel shader hashes of the title's decoration bake.
#[cfg(windows)]
const BAKE_PIXEL_SHADERS: [&str; 4] = [
    "c0a7fe77b1862e10",
    "0d1575a396dfe513",
    "b7cfd8dda91ebb6b",
    "280967ad158cee0b",
];

#[cfg(windows)]
fn bakes_by_name(bytes: &[u8]) -> bool {
    [&b"PS_DecorationBlend_"[..], b"PS_BakeDecorations_"]
        .iter()
        .any(|name| bytes.windows(name.len()).any(|w| w == *name))
}

/// Whether a container is a pixel program of the title's decoration bake
/// (all 51 `PS_DecorationBlend_*` / `PS_BakeDecorations_*` shaders, plus the
/// legacy four hashes).
#[cfg(windows)]
#[allow(dead_code)]
pub(crate) fn bakes(bytes: &[u8]) -> bool {
    bakes_by_name(bytes) || {
        let hex = blake3::hash(bytes).to_hex();
        BAKE_PIXEL_SHADERS.contains(&&hex[..16])
    }
}

/// Whether a container is `PS_CalculateExposure` (exposure metering / adaptation output).
#[cfg(windows)]
pub(crate) fn is_exposure(bytes: &[u8]) -> bool {
    const NAME: &[u8] = b"PS_CalculateExposure";
    bytes.windows(NAME.len()).any(|w| w == NAME)
}

/// `VESPER_BVH_QUARANTINE=1`: what the structure builder's stages store
/// stays in the host's copies and is not copied back into title memory. A
/// check for a first run of the whole builder: a stage that stores where
/// it should not can then not reach the title's own objects (run 98), and
/// the programs that walk the structures read the host's copies anyway.
/// shortcut: not a way to run: the title also reads results back (sizes,
/// counters) and gets none, and a copy's pages are overwritten from title
/// memory when the title writes them.
#[cfg(windows)]
pub(crate) fn builder_quarantined(this: This) -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    is_builder(this) && *ON.get_or_init(|| std::env::var_os("VESPER_BVH_QUARANTINE").is_some_and(|v| v == "1"))
}

/// Whether the title's pipeline `this` is one of the structure builder's.
#[cfg(windows)]
pub(crate) fn is_builder(this: This) -> bool {
    !this.is_null() && pipeline(this).builder
}

/// A stage of the builder was dropped after all: none runs for the rest of
/// this frame and the next (what it fed is not there).
#[cfg(windows)]
pub(crate) fn builder_rests(why: &'static str) {
    let mut b = BUILDER.lock().unwrap_or_else(|e| e.into_inner());
    let rests = crate::frame::current() + 2;
    b.rests = rests;
    BUILDER_RESTS.store(rests, std::sync::atomic::Ordering::Release);
    static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    if SAID.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 20 {
        tracing::warn!(why, "the ray-tracing structure builder rests for this frame and the next: its stages run all or none");
    }
}

/// At a dispatch of a builder pipeline: whether the builder runs (see
/// [`Builder`]).
#[cfg(windows)]
pub(crate) fn builder_runs() -> bool {
    static ALLOWED: OnceLock<bool> = OnceLock::new();
    if !*ALLOWED.get_or_init(|| std::env::var_os("VESPER_BVH_BUILDER").is_some_and(|v| v == "1")) {
        return false;
    }
    let state = BUILDER_STATE.load(std::sync::atomic::Ordering::Acquire);
    if state == BUILDER_OFF {
        return false;
    }
    let rests = BUILDER_RESTS.load(std::sync::atomic::Ordering::Acquire);
    if rests != 0 && crate::frame::current() < rests {
        return false;
    }
    if state == BUILDER_WHOLE {
        return true;
    }
    let mut b = BUILDER.lock().unwrap_or_else(|e| e.into_inner());
    if b.off == b.pipelines.len() || crate::frame::current() < b.rests {
        return false;
    }
    if b.whole {
        return true;
    }
    let missing: Vec<String> = b.pipelines.iter().filter(|p| !make::now(p)).map(|p| make::hashes(p)).collect();
    if !missing.is_empty() {
        b.off = b.pipelines.len();
        BUILDER_STATE.store(BUILDER_OFF, std::sync::atomic::Ordering::Release);
        tracing::warn!(
            missing = missing.len(),
            of = b.pipelines.len(),
            which = ?missing,
            "the ray-tracing structure builder stays off: not all of its programs have a host pipeline, and its stages run all or none"
        );
        return false;
    }
    b.off = 0;
    tracing::info!(
        pipelines = b.pipelines.len(),
        "the ray-tracing structure builder runs: all of its programs have host pipelines"
    );
    b.whole = true;
    BUILDER_STATE.store(BUILDER_WHOLE, std::sync::atomic::Ordering::Release);
    true
}

/// Whether a console program can store to buffer memory: it has a buffer,
/// typed-buffer, scalar-memory, flat or global store or atomic, or code
/// that is not all known (an instruction of those kinds outside our table,
/// an indirect jump, code that does not decode). Stores to textures
/// (image instructions) and to the program's own scratch memory do not
/// count: neither reaches a buffer's host copy. After upstream #413,
/// which leaves scalar-memory stores out and counts image stores.
#[cfg(windows)]
fn stores(program: &vesper_shader::NativeProgram) -> bool {
    use vesper_shader::gfx10::{Encoding, decode};
    let Ok(code) = decode(&program.code) else {
        return true;
    };
    code.iter().any(|i| {
        let name = i.name();
        match i.encoding {
            Encoding::Mubuf
            | Encoding::Mtbuf
            | Encoding::Smem
            | Encoding::Flat
            | Encoding::Global => name.is_none_or(|n| {
                (n.contains("store") || n.contains("atomic")) && !n.contains("scratch")
            }),
            Encoding::Sop1 => name.is_none_or(|n| matches!(n, "s_setpc_b64" | "s_swappc_b64")),
            _ => false,
        }
    })
}

/// Whether a console program can store to memory through raw addresses
/// (`crate::memory`): a flat or global store or atomic, or code that does
/// not decode. The programs that only walk ray-tracing structures do not,
/// whatever they store through views.
#[cfg(windows)]
fn stores_by_address(program: &vesper_shader::NativeProgram) -> bool {
    use vesper_shader::gfx10::{Encoding, decode};
    let Ok(code) = decode(&program.code) else {
        return true;
    };
    code.iter().any(|i| {
        matches!(i.encoding, Encoding::Flat | Encoding::Global)
            && i.name()
                .is_none_or(|n| (n.contains("store") || n.contains("atomic")) && !n.contains("scratch"))
    })
}

#[repr(C)]
struct Pipeline {
    object: Object,
    packet: [u32; 8],
    /// Each used stage's container.
    shaders: Vec<Arc<Shader>>,
    /// Whether a list has bound it yet (its shaders are logged then).
    bound: std::sync::atomic::AtomicBool,
    /// What its host pipeline is made from, and the host pipeline once made
    /// (by a worker: the title may release the pipeline meanwhile).
    #[cfg(windows)]
    host: Arc<make::Pending>,
    /// One of the ray-tracing structure builder's ([`Builder`]).
    #[cfg(windows)]
    builder: bool,
    /// One of the title's passes that only serve rays ([`for_rays`]).
    #[cfg(windows)]
    rt_only: RayOnly,
}
const _: () = assert!(offset_of!(Pipeline, packet) == 0x10);

/// Stage names, in description order.
const GRAPHICS_STAGES: [&str; 5] = ["vertex", "pixel", "domain", "hull", "geometry"];

fn pipeline<'a>(this: This) -> &'a Pipeline {
    // SAFETY: the title passes one of our pipelines.
    unsafe { &*this.cast::<Pipeline>() }
}

/// List method: logs each pipeline's shaders the first time a list binds
/// it, so a run lists the shaders its frames need first.
pub(crate) fn bound(this: This) {
    if this.is_null() {
        return;
    }
    let p = pipeline(this);
    if p.bound.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let frame = crate::frame::current();
    for shader in &p.shaders {
        tracing::info!(pipeline = ?this, frame, stage = shader.stage, size = shader.container.len(), hash = %shader.hash, "first bind");
    }
}

/// The host pipeline of a title pipeline; `None` if one of its shaders does
/// not translate, the host refuses it, or it is still being made (its first
/// use starts that, see [`make`]).
#[cfg(windows)]
pub(crate) fn host_pipeline<'a>(this: This) -> Option<&'a host::HostPipeline> {
    if this.is_null() {
        return None;
    }
    make::ready(&pipeline(this).host)
}

/// Host pipelines queued and not made yet.
#[cfg(windows)]
pub(crate) fn making() -> u64 {
    make::waiting()
}

/// Draws and dispatches dropped since the last [`take_drops`], by reason
/// (diagnostics).
#[cfg(all(windows, feature = "diagnostics"))]
static DROPS: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);

/// Shader hashes as printed in the pipeline diagnostics.
#[cfg(all(windows, feature = "diagnostics"))]
fn parse_skip_hashes(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|hash| !hash.is_empty())
        .filter_map(|hash| {
            if hash.len() == 16 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                Some(hash.to_ascii_lowercase())
            } else {
                tracing::warn!(
                    hash,
                    "VESPER_SKIP_PIPELINES expects 16-digit shader hashes"
                );
                None
            }
        })
        .collect()
}

#[cfg(all(windows, feature = "diagnostics"))]
fn skipped_shader(p: &Pipeline) -> Option<&str> {
    static HASHES: OnceLock<Vec<String>> = OnceLock::new();
    let hashes = HASHES.get_or_init(|| {
        let value = std::env::var("VESPER_SKIP_PIPELINES").unwrap_or_default();
        parse_skip_hashes(&value)
    });
    if hashes.is_empty() {
        return None;
    }
    p.shaders
        .iter()
        .find(|shader| hashes.contains(&shader.hash))
        .map(|shader| shader.hash.as_str())
}

#[cfg(all(windows, feature = "diagnostics"))]
pub(crate) fn is_skipped(this: This) -> bool {
    !this.is_null() && skipped_shader(pipeline(this)).is_some()
}

/// Counts a draw or dispatch of `this` intentionally skipped or dropped
/// for want of a host pipeline (diagnostics).
#[cfg(all(windows, feature = "diagnostics"))]
pub(crate) fn note_drop(this: This) {
    let why = if this.is_null() {
        Some("no pipeline set".to_owned())
    } else {
        let p = pipeline(this);
        skipped_shader(p)
            .map(|hash| format!("skipped shader {hash}"))
            .or_else(|| make::missing(&p.host))
    };
    if let Some(why) = why {
        note_why(why);
    }
}

/// Counts a draw or dispatch dropped for `why` (diagnostics).
#[cfg(all(windows, feature = "diagnostics"))]
pub(crate) fn note_why(why: String) {
    crate::capture::op(0, || format!("DROPPED {why}"));
    let mut drops = DROPS.lock().unwrap_or_else(|e| e.into_inner());
    *drops.get_or_insert_with(HashMap::new).entry(why).or_default() += 1;
}

/// The drops counted since the last call, most first (diagnostics).
#[cfg(all(windows, feature = "diagnostics"))]
pub(crate) fn take_drops() -> Vec<(String, u64)> {
    let drops = DROPS.lock().unwrap_or_else(|e| e.into_inner()).take();
    let mut drops: Vec<(String, u64)> = drops.into_iter().flatten().collect();
    // Frame reports only show the first 40 reasons. Keep ties ordered so
    // a HashMap iteration order change cannot change which reasons appear.
    drops.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    drops
}

/// The stage's container, if it has one.
fn copy(stage: &'static str, code: &Bytecode) -> Option<Arc<Shader>> {
    if code.code.is_null() || code.size == 0 {
        return None;
    }
    // SAFETY: the title passes `size` bytes of shader code.
    Some(shader(stage, unsafe {
        std::slice::from_raw_parts(code.code, code.size)
    }))
}

fn hand_out(
    shaders: Vec<Arc<Shader>>,
    #[cfg(windows)] graphics: Option<Box<host::GraphicsState>>,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    tracing::trace!(?shaders, "pipeline state");
    #[cfg(windows)]
    let host = Arc::new(make::Pending::new(shaders.clone(), graphics));
    #[cfg(windows)]
    known::note(host.key(), &shaders, host.graphics.as_deref());
    #[cfg(windows)]
    make::early(&host);
    #[cfg(windows)]
    let builder = of_builder(&shaders);
    #[cfg(windows)]
    if builder {
        // Another stage: the group is looked at again at its next dispatch.
        let mut b = BUILDER.lock().unwrap_or_else(|e| e.into_inner());
        b.pipelines.push(host.clone());
        b.whole = false;
        BUILDER_STATE.store(BUILDER_PENDING, std::sync::atomic::Ordering::Release);
    }
    let pipeline = Box::new(Pipeline {
        object: Object::new(&FUNCTIONS),
        packet: [0; 8],
        #[cfg(windows)]
        host,
        #[cfg(windows)]
        builder,
        #[cfg(windows)]
        rt_only: shaders
            .iter()
            .filter(|s| s.stage == "compute")
            .map(|s| s.rt_only)
            .find(|k| *k != RayOnly::No)
            .unwrap_or(RayOnly::No),
        shaders,
        bound: std::sync::atomic::AtomicBool::new(false),
    });
    object::hand_out(PIPELINE, pipeline, iid, &PIPELINE_IIDS, out)
}

/// Device method.
pub(crate) extern "system" fn create_graphics(
    _: This,
    desc: *const GraphicsHead,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    let stages = GRAPHICS_STAGES.iter().zip(&desc.stages);
    let shaders = stages.filter_map(|(s, c)| copy(s, c)).collect();
    hand_out(
        shaders,
        #[cfg(windows)]
        None,
        iid,
        out,
    )
}

/// Device method.
pub(crate) extern "system" fn create_compute(
    _: This,
    desc: *const ComputeHead,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    hand_out(
        copy("compute", &desc.stage).into_iter().collect(),
        #[cfg(windows)]
        None,
        iid,
        out,
    )
}

/// Device method 0x1f0: the plain compute description plus console
/// extensions `(desc, extension count, extensions, iid, out)`.
/// shortcut: the extensions (console shader settings) are ignored, as is
/// the rest of the description.
pub(crate) extern "system" fn create_compute_x(
    this: This,
    desc: *const ComputeHead,
    _extensions: u32,
    _extended: *const u8,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    create_compute(this, desc, iid, out)
}

/// A pipeline described as a stream: its size and the subobjects, each a
/// type then its data, padded to 8 bytes.
#[repr(C)]
pub(crate) struct StreamDesc {
    size: usize,
    stream: *const u8,
}

/// A subobject type's size (type included), and the stage it is if it is a
/// shader. The console numbers amplification and mesh shaders 23 and 24
/// (PC: 24 and 25); its own types from 25 on are not sized yet.
fn subobject(kind: u32) -> Option<(usize, Option<&'static str>)> {
    let stage = |name| Some((24, Some(name)));
    match kind {
        1 => stage("vertex"),
        2 => stage("pixel"),
        3 => stage("domain"),
        4 => stage("hull"),
        5 => stage("geometry"),
        6 => stage("compute"),
        23 => stage("amplification"),
        24 => stage("mesh"),
        0 => Some((16, None)),
        12 | 19 => Some((24, None)),
        7 | 15 => Some((40, None)),
        8 => Some((336, None)),
        10 => Some((48, None)),
        11 => Some((56, None)),
        17 => Some((16, None)),
        21 => Some((64, None)),
        22 => Some((32, None)),
        9 | 13 | 14 | 16 | 18 | 20 => Some((8, None)),
        _ => None,
    }
}

/// Device method: a pipeline from a stream; the shaders are kept, and the
/// graphics state for the host pipeline.
pub(crate) extern "system" fn create_stream(
    _: This,
    desc: *const StreamDesc,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(desc) = (unsafe { desc.as_ref() }) else {
        return E_INVALIDARG;
    };
    if desc.stream.is_null() {
        return E_INVALIDARG;
    }
    let mut shaders = Vec::new();
    #[cfg(windows)]
    let mut graphics = host::GraphicsState::default();
    let mut at = 0;
    while at + 8 <= desc.size {
        // SAFETY: inside the stream the title passes.
        let kind = unsafe { desc.stream.add(at).cast::<u32>().read_unaligned() };
        let Some((size, stage)) = subobject(kind) else {
            tracing::warn!(
                kind,
                at,
                "pipeline subobject of unknown size; the rest is ignored"
            );
            break;
        };
        if let Some(stage) = stage {
            // SAFETY: a shader subobject has its bytecode at +8.
            let code = unsafe { &*desc.stream.add(at + 8).cast::<Bytecode>() };
            shaders.extend(copy(stage, code));
        }
        #[cfg(windows)]
        // SAFETY: a whole subobject of this kind lies at `at`.
        unsafe {
            graphics.read(kind, desc.stream.add(at))
        };
        at += size;
    }
    hand_out(
        shaders,
        #[cfg(windows)]
        Some(Box::new(graphics)),
        iid,
        out,
    )
}

extern "system" fn query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    let found = object::is(iid, &PIPELINE_IIDS).then_some(this);
    object::answer(PIPELINE, iid, found, out)
}
extern "system" fn release(this: This) -> u32 {
    object::release_boxed::<Pipeline>(this)
}

/// IUnknown 3, object 4, device child 1, pipeline 3.
static FUNCTIONS: Table<24> = {
    let mut f = object::d3d12_object(object::missing_table::<PIPELINE, 24>());
    f[0] = query as *const ();
    f[2] = release as *const ();
    f[7] = object::parent_device as *const (); // 0x38
    Table(f)
};

#[cfg(windows)]
pub(crate) mod host;
#[cfg(windows)]
pub mod known;
#[cfg(windows)]
pub(crate) mod library;
#[cfg(windows)]
mod make;

/// Lets the pipeline library's mapped file go from memory when no pipeline
/// has loaded for a while (`library::trim`) and prunes expired weak entries
/// from [`SHADERS`]; called by the host's sweep.
#[cfg(windows)]
pub(crate) fn trim_library() {
    library::trim();
    if let Ok(mut shaders) = SHADERS.try_lock()
        && let Some(map) = shaders.as_mut()
    {
        map.retain(|_, weak| weak.strong_count() > 0);
    }
}

/// The pipeline library's part of the report when the host device is
/// removed (`library::removal_note`).
#[cfg(windows)]
pub(crate) fn library_removal_note() -> String {
    library::removal_note()
}

/// Keeps compiled host pipelines, and the list of title pipelines to start
/// early, in `dir` (a folder of the cache) across runs.
#[cfg(windows)]
pub fn use_pipeline_cache(dir: std::path::PathBuf) {
    library::use_pipeline_cache(dir);
}

/// Saves the pipeline cache now if anything was added (at the end of a run).
#[cfg(windows)]
pub fn save_pipeline_cache() {
    library::save(true);
    known::flush();
}

#[cfg(test)]
mod tests {
    #[cfg(all(windows, feature = "diagnostics"))]
    #[test]
    fn skip_hashes_accepts_full_hashes_only() {
        assert!(super::parse_skip_hashes(" , ").is_empty());
        assert_eq!(
            super::parse_skip_hashes(" 0123456789ABCDEF, 0123456789abcde, xyz, 0011223344556677,"),
            ["0123456789abcdef", "0011223344556677"]
        );
    }

    use super::*;
    use crate::object::{S_OK, slot};

    fn shaders(p: This) -> Vec<(&'static str, Vec<u8>)> {
        pipeline(p)
            .shaders
            .iter()
            .map(|s| (s.stage, s.container.clone()))
            .collect()
    }

    #[test]
    fn pipelines_keep_their_shaders() {
        let (vs, ps) = ([1u8, 2, 3], [4u8; 5]);
        let none = || Bytecode {
            code: std::ptr::null(),
            size: 0,
        };
        let desc = GraphicsHead {
            root: std::ptr::null(),
            stages: [
                Bytecode {
                    code: vs.as_ptr(),
                    size: vs.len(),
                },
                Bytecode {
                    code: ps.as_ptr(),
                    size: ps.len(),
                },
                none(),
                none(),
                none(),
            ],
        };
        let mut p = std::ptr::null();
        assert_eq!(
            create_graphics(std::ptr::null(), &desc, &PIPELINE_IIDS[0], &mut p),
            S_OK
        );
        assert_eq!(
            shaders(p),
            [("vertex", vs.to_vec()), ("pixel", ps.to_vec())]
        );
        // A second pipeline with the same pixel shader shares its container.
        let mut q = std::ptr::null();
        create_graphics(std::ptr::null(), &desc, &PIPELINE_IIDS[0], &mut q);
        assert!(Arc::ptr_eq(
            &pipeline(p).shaders[1],
            &pipeline(q).shaders[1]
        ));
        assert_eq!(slot::<extern "system" fn(This) -> u32>(p, 0x10)(p), 0);
    }

    /// The stream layout the title builds (title+0x86f090): root
    /// signature, five shader slots (the first a mesh shader), blend, sample
    /// mask, rasterizer, depth-stencil 1, sample description, input layout,
    /// topology, render target and depth formats: 0x2b0 bytes.
    #[test]
    fn streams_yield_their_shaders() {
        let (ms, ps) = ([9u8; 7], [4u8; 5]);
        let mut stream = vec![0u8; 0x2b0];
        let mut put = |at: usize, v: u64| stream[at..at + 8].copy_from_slice(&v.to_le_bytes());
        for (at, kind) in [
            (0x10, 24),
            (0x28, 2),
            (0x40, 3),
            (0x58, 4),
            (0x70, 5),
            (0x88, 8),
            (0x1d8, 9),
            (0x1e0, 10),
            (0x210, 21),
            (0x250, 17),
            (0x260, 12),
            (0x278, 14),
            (0x280, 15),
            (0x2a8, 16),
        ] {
            put(at, kind);
        }
        put(0x18, ms.as_ptr() as u64);
        put(0x20, ms.len() as u64);
        put(0x30, ps.as_ptr() as u64);
        put(0x38, ps.len() as u64);
        // Topology type 3 (triangles), one render target of format 28.
        put(0x278, 14 | 3 << 32);
        put(0x280, 15 | 28 << 32);
        put(0x2a0, 1 << 32);
        let desc = StreamDesc {
            size: stream.len(),
            stream: stream.as_ptr(),
        };
        let mut p = std::ptr::null();
        let hr = create_stream(std::ptr::null(), &desc, &PIPELINE_IIDS[0], &mut p);
        assert_eq!(hr, S_OK);
        assert_eq!(shaders(p), [("mesh", ms.to_vec()), ("pixel", ps.to_vec())]);
        #[cfg(windows)]
        {
            let g = pipeline(p).host.graphics.as_deref().unwrap();
            assert_eq!(g.topology.0, 3);
            assert_eq!(
                (g.targets.NumRenderTargets, g.targets.RTFormats[0].0),
                (1, 28)
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn bvh_inputs_hashes_and_skips() {
        assert_eq!(BVH_INPUTS.len(), 41);
        for h in BVH_INPUTS {
            assert_eq!(h.len(), 16);
            assert!(h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        }
        assert!(bvh_input("023439f44041b689"));
        assert!(bvh_input("f16876929fa64f9f"));
        assert!(!bvh_input("0000000000000000"));
        assert!(!bvh_input_skipped(std::ptr::null()));
        let non_bvh_desc = ComputeHead {
            root: std::ptr::null(),
            stage: Bytecode { code: b"CS_Other_01".as_ptr(), size: 11 },
        };
        let mut p = std::ptr::null();
        assert_eq!(create_compute(std::ptr::null(), &non_bvh_desc, &PIPELINE_IIDS[0], &mut p), S_OK);
        assert!(!bvh_input_skipped(p));
    }

    #[cfg(windows)]
    #[test]
    fn ray_programs_and_safety_guards() {
        assert_eq!(
            for_rays(b"..\0CSComputeSkinningRigidVelocity_1c34db0a_Wrapped\0.."),
            RayOnly::Skin
        );
        assert_eq!(
            for_rays(b"..\0CS_PedStandardSkinning_3_00aa11bb_Wrapped\0.."),
            RayOnly::No
        );
        assert_eq!(for_rays(b"computeclothSkinning"), RayOnly::No);
        assert_eq!(
            for_rays(b"..\0CSGenerateHairVB_c88a8f19_Wrapped\0.."),
            RayOnly::HairVb
        );
        assert_eq!(
            for_rays(b"..\0CS_RaytracingResolve_Opaque_12345678_Wrapped\0.."),
            RayOnly::Resolve
        );
        assert_eq!(
            for_rays(b"..\0CS_ScreenProbes_ActivateRays_0_Wrapped\0.."),
            RayOnly::Activate
        );
        assert_eq!(
            for_rays(b"..\0CS_ScreenProbes_TraceRays_RayBinning_BVH_Mixed\0.."),
            RayOnly::Trace
        );
        assert_eq!(
            for_rays(b"..\0CS_ScreenProbes_TraceRays_Voxels\0.."),
            RayOnly::No
        );
        assert_eq!(
            for_rays(b"..\0CS_ScreenProbes_TraceRays_Fallback\0.."),
            RayOnly::No
        );
        assert_eq!(
            for_rays(b"..\0CS_RaytraceVBuffer_ShaderBinning_WithFar\0.."),
            RayOnly::Trace
        );
        assert_eq!(
            for_rays(b"..\0CS_RaytraceVBuffer_Voxels_RayBinning\0.."),
            RayOnly::No
        );
        assert_eq!(
            for_rays(b"..\0CS_RaytraceVBuffer_Fallback\0.."),
            RayOnly::No
        );
        assert_eq!(
            for_rays(b"..\0CS_GenerateShadowMasks_Raytraced_01\0.."),
            RayOnly::ShadowMask
        );
        assert_eq!(
            for_rays(b"..\0CS_TransmissionVolumetrics_Tiled_5dc3b259_Wrapped\0.."),
            RayOnly::WaterLight
        );
        assert_eq!(
            for_rays(b"..\0CS_TransmissionVolumetrics_Tiled_LocalLights_6f225b64_Wrapped\0.."),
            RayOnly::WaterLight
        );

        let make_cs = |code: &[u8]| -> This {
            let desc = ComputeHead {
                root: std::ptr::null(),
                stage: Bytecode { code: code.as_ptr(), size: code.len() },
            };
            let mut p = std::ptr::null();
            assert_eq!(create_compute(std::ptr::null(), &desc, &PIPELINE_IIDS[0], &mut p), S_OK);
            p
        };
        let skin = make_cs(b"CSComputeSkinningRigidVelocity_1c34db0a");
        let hair = make_cs(b"CSGenerateHairVB_c88a8f19");
        let voxels = make_cs(b"CS_ScreenProbes_TraceRays_Voxels");
        let shadow = make_cs(b"CS_GenerateShadowMasks_Raytraced_01");
        let water = make_cs(b"CS_TransmissionVolumetrics_Tiled_5dc3b259");
        assert!(ray_only_skipped(skin));
        assert!(!ray_only_skipped(hair), "CSGenerateHairVB must stay ON by default");
        assert!(!ray_only_skipped(voxels), "*_Voxels must be preserved");
        assert!(!ray_only_skipped(shadow), "ShadowMask skip is opt-in");
        assert!(!ray_only_skipped(water), "CS_TransmissionVolumetrics_Tiled must stay ON");
    }

    #[cfg(windows)]
    #[test]
    fn bake_and_exposure_programs_are_known_by_name() {
        assert!(bakes(b"..\0PS_DecorationBlend_0011_ff00f5de_Wrapped\0.."));
        assert!(bakes(b"PS_BakeDecorations_0100_583f45fe_Wrapped"));
        assert!(!bakes(b"PS_PedSkin_0001"));
        assert!(is_exposure(b"..\0PS_CalculateExposure_396dfccc_Wrapped\0.."));
        assert!(!is_exposure(b"PS_SetExposurePrevious"));
    }

    #[test]
    fn released_pipelines_drop_unreferenced_shaders() {
        let code = b"VESPER_UNIQUE_RELEASE_SHADER_BYTES_7c39a1";
        let full = *blake3::hash(code).as_bytes();
        let desc = ComputeHead {
            root: std::ptr::null(),
            stage: Bytecode { code: code.as_ptr(), size: code.len() },
        };
        let (mut p, mut q) = (std::ptr::null(), std::ptr::null());
        assert_eq!(create_compute(std::ptr::null(), &desc, &PIPELINE_IIDS[0], &mut p), S_OK);
        assert_eq!(create_compute(std::ptr::null(), &desc, &PIPELINE_IIDS[0], &mut q), S_OK);
        // Live pipelines still deduplicate through the weak table.
        assert!(Arc::ptr_eq(&pipeline(p).shaders[0], &pipeline(q).shaders[0]));
        let weak = {
            let shaders = SHADERS.lock().unwrap_or_else(|e| e.into_inner());
            shaders.as_ref().unwrap().get(&full).unwrap().clone()
        };
        assert!(weak.upgrade().is_some());
        // Releasing one pipeline keeps the shared shader alive for the other.
        assert_eq!(slot::<extern "system" fn(This) -> u32>(p, 0x10)(p), 0);
        assert!(weak.upgrade().is_some());
        // Releasing the last pipeline drops the shader container cleanly.
        assert_eq!(slot::<extern "system" fn(This) -> u32>(q, 0x10)(q), 0);
        assert!(weak.upgrade().is_none());
        #[cfg(windows)]
        {
            trim_library();
            let shaders = SHADERS.lock().unwrap_or_else(|e| e.into_inner());
            assert!(!shaders.as_ref().unwrap().contains_key(&full));
        }
    }
}
