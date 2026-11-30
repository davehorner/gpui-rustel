use crate::control::{Control, FOREGROUND};
use gpui_nightshade::{
    host::ViewportHost,
    presentation::{AlphaMode, readback::ReadbackRing},
    wgpu,
};
use nightshade::{ecs::Entity, prelude::nalgebra_glm as glm};
use nightshade_animation::contract::AnimationPlayer;
use nightshade_render::{
    components::{BoundingVolume, MaterialRef, RenderMesh},
    data::material::Material,
};
use nightshade_scene::contract::{GlobalTransform, LocalTransform, primitives::Visibility};
use nightshade_viewer_core::{
    ViewerAction, ViewerArguments, ViewerConnection, ViewerCorePlugin, ViewerRuntime,
};
use std::sync::{Arc, Mutex, atomic::Ordering};

pub type Frames = Arc<Mutex<Option<(u32, u32, Vec<u8>)>>>;

pub fn run(control: Arc<Control>, frames: Frames) {
    if let Err(error) = render(control.clone(), frames) {
        control.report(format!("Scene error: {error}"));
    }
}

fn render(control: Arc<Control>, frames: Frames) -> Result<(), Box<dyn std::error::Error>> {
    control.report("Creating Nightshade Vulkan renderer");
    let connection = ViewerConnection::default();
    let mut host = pollster::block_on(ViewerRuntime::with_options(
        ViewerArguments {
            no_agent: false,
            agent_port: Some(crate::mcp::PORT),
            preview: true,
            ..Default::default()
        },
        wgpu::Backends::VULKAN,
        640,
        360,
        connection.clone(),
        ViewerCorePlugin {
            persist_settings: false,
            remote_catalogs: false,
        },
    ))?;
    nightshade_viewer_core::set_mcp_extension(&host.world, crate::mcp::extension(control.clone()));
    log::info!(
        "Android scene MCP requested on 127.0.0.1:{}",
        crate::mcp::PORT
    );
    control.report("Nightshade renderer ready; importing Fox");
    for action in [
        ViewerAction::SetGrid(false),
        ViewerAction::SetShowSky(false),
        ViewerAction::SetAtmosphere(0),
        ViewerAction::SetBloom(false),
        ViewerAction::SetSsao(false),
    ] {
        let _ = connection.submit(action);
    }
    host.world
        .res_mut::<nightshade_render::data::config::RenderSettings>()
        .clear_color = [0.003, 0.006, 0.012, 1.];
    {
        let state = host
            .world
            .res_mut::<nightshade_render::data::config::RendererState>();
        state.gpu_batching_enabled = false;
        state.gpu_culling_enabled = false;
        state.occlusion_culling_enabled = false;
    }
    let mut import =
        nightshade_gltf::commands::import_gltf_from_bytes(include_bytes!("../../assets/fox.glb"))?;
    let fox_mesh = import
        .meshes
        .values()
        .find(|mesh| mesh.skin_data.is_some())
        .cloned()
        .ok_or("Fox has no skinned geometry")?;
    let prefab = import.prefabs.first().cloned().ok_or("Fox has no prefab")?;
    let (_, reach) = nightshade_prefab::queries::prefab_reach(&prefab, &import.meshes);
    let scale = 1.5 / reach.max(0.001);
    let (low, high) = nightshade_prefab::queries::prefab_bounds(&prefab, &import.meshes)
        .ok_or("Fox has no bounds")?;
    let position = glm::vec3(
        -(low.x + high.x) * 0.5 * scale,
        -low.y * scale,
        -(low.z + high.z) * 0.5 * scale,
    );
    log::info!("Fox bounds: low={low:?} high={high:?} position={position:?}");
    let clips = import.animations.clone();
    let skins = import.skins.clone();
    let parts = nightshade_prefab::resources::prefab_parts(&mut host.world.resources);
    let mut spawn = nightshade_prefab::PrefabSpawn {
        storage: &mut host.world.storage,
        parts,
    };
    nightshade_prefab::queue_model_load(&mut spawn, &mut import);
    let root = nightshade_prefab::commands::spawn_prefab_with_skins(
        &mut spawn,
        &prefab,
        &clips,
        &skins,
        glm::Vec3::zeros(),
    );
    let player = spawn
        .storage
        .get_mut::<AnimationPlayer>(root)
        .ok_or("Fox has no animation")?;
    player.current_clip = player
        .clips
        .iter()
        .position(|clip| clip.name.eq_ignore_ascii_case("Run"));
    player.playing = true;
    player.looping = true;
    player.speed = 0.;
    let nodes: Vec<Entity> = player.node_index_to_entity.values().copied().collect();
    let meshes: Vec<Entity> = nodes
        .into_iter()
        .filter(|e| spawn.storage.has::<RenderMesh>(*e))
        .collect();
    log::info!("Fox imported: meshes={} scale={scale}", meshes.len());
    let material = nightshade_render::commands::material_registry::material_registry_insert(
        host.world.res_mut(),
        "android-fox".into(),
        Material {
            base_color: [0.12, 0.95, 0.82, 1.],
            unlit: true,
            double_sided: true,
            ..Default::default()
        },
    );
    for mesh in &meshes {
        host.world.storage.set(*mesh, MaterialRef::new(material));
        host.world.storage.set(*mesh, Visibility { visible: true });
    }
    host.world.storage.set(root, Visibility { visible: true });
    host.world.storage.set(
        root,
        LocalTransform {
            translation: position,
            scale: glm::vec3(scale, scale, scale),
            ..Default::default()
        },
    );
    nightshade_render::commands::mesh_cache::mesh_cache_insert(
        host.world.res_mut(),
        "Cube".into(),
        nightshade_render::data::procedural_meshes::create_cube_mesh(),
    );
    let floor_material = nightshade_render::commands::material_registry::material_registry_insert(
        host.world.res_mut(),
        "android-floor".into(),
        Material {
            base_color: [0.08, 0.12, 0.16, 1.],
            unlit: true,
            ..Default::default()
        },
    );
    let floor = host.world.storage.spawn((
        RenderMesh::new("Cube"),
        MaterialRef::new(floor_material),
        BoundingVolume::from_mesh_type("Cube"),
        LocalTransform {
            translation: glm::vec3(0., -0.12, 0.),
            scale: glm::vec3(3., 0.1, 3.),
            ..Default::default()
        },
        GlobalTransform::default(),
        Visibility { visible: true },
    ));
    nightshade_render::commands::mesh_state::mesh_state_mark_entity_added(
        host.world.res_mut(),
        floor,
    );
    let mut generated = meshes.clone();
    generated.extend([root, floor]);
    nightshade_viewer_core::register_generated_scene_entities(&mut host.world, &generated);
    // ViewerRuntime's public camera navigation is relative. This fixture owns
    // an absolute framing, just like the shared music stage.
    use nightshade_camera_controller::contract::{PanOrbitCamera, compute_pan_orbit_transform};
    let camera = host
        .world
        .storage
        .query_ref::<&PanOrbitCamera>()
        .iter()
        .next()
        .map(|(entity, _)| entity);
    if let Some(camera) = camera {
        let orbit = host
            .world
            .storage
            .get_mut::<PanOrbitCamera>(camera)
            .ok_or("Missing orbit camera")?;
        orbit.radius = 4.;
        orbit.target_radius = 4.;
        orbit.yaw = 0.6;
        orbit.target_yaw = 0.6;
        orbit.pitch = 0.25;
        orbit.target_pitch = 0.25;
        orbit.focus = glm::vec3(0., 0.6, 0.);
        orbit.target_focus = orbit.focus;
        let (translation, rotation) =
            compute_pan_orbit_transform(orbit.focus, orbit.yaw, orbit.pitch, orbit.radius);
        host.world.storage.set(
            camera,
            LocalTransform {
                translation,
                rotation,
                ..Default::default()
            },
        );
    }
    let r = host.renderer();
    let fox_draw = crate::fox_draw::FoxDraw::new(
        r,
        &fox_mesh
            .skin_data
            .as_ref()
            .ok_or("Missing Fox vertices")?
            .skinned_vertices,
        &fox_mesh.indices,
        *meshes.first().ok_or("Missing Fox entity")?,
        material.index,
    );
    let mut ring = ReadbackRing::new(
        &r.device,
        640,
        360,
        0,
        r.surface_format,
        AlphaMode::Opaque,
        2,
    )?;
    let mut sequence = 0;
    let mut first = true;
    control.report("Fox ready; submitting scene frames");
    while !control.stop.load(Ordering::Acquire) {
        if !FOREGROUND.load(Ordering::Acquire) {
            host.service_hidden()?;
            std::thread::sleep(std::time::Duration::from_millis(50));
            continue;
        }
        let player = host
            .world
            .storage
            .get_mut::<AnimationPlayer>(root)
            .ok_or("Fox animation disappeared")?;
        if let Some(clip) = player.current_clip.and_then(|i| player.clips.get(i)) {
            player.time = control.seconds().rem_euclid(clip.duration.max(0.001));
        }
        host.render()?;
        fox_draw.draw(
            host.renderer(),
            host.world
                .res::<nightshade_render::data::config::RendererState>(),
        )?;
        let r = host.renderer();
        sequence += 1;
        ring.enqueue(
            &r.device,
            &r.queue,
            r.external_output.as_ref().ok_or("Missing scene output")?,
            sequence,
        )?;
        r.device.poll(wgpu::PollType::Poll)?;
        if let Some(frame) = ring.take_latest() {
            if first {
                control.report("First Nightshade GPU frame complete");
                first = false;
            }
            *frames.lock().unwrap() = Some((frame.width, frame.height, frame.rgba));
        }
        std::thread::sleep(std::time::Duration::from_millis(33));
    }
    Ok(())
}
