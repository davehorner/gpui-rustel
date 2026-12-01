//! One Nightshade simulation, skeletal animation and stage for desktop and WebGPU.
use crate::{
    bridge::Shared,
    model::{COLORS, Frame, Settings},
};
use gpui_nightshade::{
    host::{CameraPose, ViewportHost, WgpuRenderer},
    wgpu,
};
use nightshade::{ecs::Entity, prelude::nalgebra_glm as glm};
use nightshade_animation::contract::AnimationPlayer;
use nightshade_render::{
    components::{BoundingVolume, MaterialRef, RenderMesh},
    data::{asset_id::MaterialId, material::Material},
};
use nightshade_scene::contract::{
    GlobalTransform, LocalTransform,
    primitives::{Name, Visibility},
};
use nightshade_text::contract::{Text, TextProperties, TextState};
use nightshade_viewer_core::{ViewerArguments, ViewerConnection, ViewerCorePlugin, ViewerRuntime};
use std::collections::BTreeMap;

struct Fox {
    root: Entity,
    meshes: Vec<Entity>,
    material: MaterialId,
    tint: (u32, u8),
}
struct FoxAsset {
    prefab: nightshade_prefab::contract::Prefab,
    animations: Vec<nightshade_animation::contract::AnimationClip>,
    skins: Vec<nightshade_prefab::data::ModelSkin>,
}
struct Label {
    entity: Entity,
    text: String,
}
pub struct Stage {
    host: ViewerRuntime,
    shared: Shared,
    settings: Settings,
    boxes: Vec<Entity>,
    labels: Vec<Label>,
    used: usize,
    labels_used: usize,
    materials: BTreeMap<u32, MaterialId>,
    fox_asset: FoxAsset,
    foxes: Vec<Fox>,
    fox_scale: f32,
    fox_floor: f32,
    #[cfg(not(target_arch = "wasm32"))]
    scene_catalogue_at: web_time::Instant,
    camera: CameraPose,
    camera_zoom_offset: glm::Vec3,
    camera_reframe: u64,
    label_eye: glm::Vec3,
    label_forward: glm::Vec3,
    label_pixel_ratio: f32,
}
impl Stage {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open(
        shared: Shared,
        settings: Settings,
        backends: wgpu::Backends,
        w: u32,
        h: u32,
    ) -> Result<Box<dyn ViewportHost>, Box<dyn std::error::Error>> {
        #[cfg(target_os = "android")]
        let _initialization = crate::android::initialization();
        let host = pollster::block_on(Self::open_async(shared, settings, backends, w, h))?;
        #[cfg(target_os = "android")]
        host.renderer().device.poll(wgpu::PollType::wait_indefinitely())?;
        Ok(host)
    }
    pub async fn open_async(
        shared: Shared,
        settings: Settings,
        backends: wgpu::Backends,
        w: u32,
        h: u32,
    ) -> Result<Box<dyn ViewportHost>, Box<dyn std::error::Error>> {
        Ok(Box::new(
            Self::build(shared, settings, backends, w, h).await?,
        ))
    }
    async fn build(
        shared: Shared,
        settings: Settings,
        backends: wgpu::Backends,
        w: u32,
        h: u32,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let connection = ViewerConnection::default();
        #[cfg(not(target_arch = "wasm32"))]
        let agent_port = settings.lock().unwrap().agent_port;
        #[cfg(target_arch = "wasm32")]
        let agent_port: Option<u16> = None;
        let mut host = ViewerRuntime::with_options(
            ViewerArguments {
                no_agent: agent_port.is_none(),
                agent_port,
                preview: true,
                ..Default::default()
            },
            backends,
            w,
            h,
            connection.clone(),
            ViewerCorePlugin {
                persist_settings: false,
                remote_catalogs: false,
            },
        )
        .await?;
        for action in [
            nightshade_viewer_core::ViewerAction::SetGrid(false),
            nightshade_viewer_core::ViewerAction::SetShowSky(false),
            nightshade_viewer_core::ViewerAction::SetAtmosphere(0),
            nightshade_viewer_core::ViewerAction::SetBloom(false),
            nightshade_viewer_core::ViewerAction::SetSsao(false),
        ] {
            let _ = connection.submit(action);
        }
        host.world
            .res_mut::<nightshade_render::data::config::RenderSettings>()
            .clear_color = [0.003, 0.006, 0.012, 1.];
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(extension) = settings.lock().unwrap().music_mcp.clone() {
            nightshade_viewer_core::set_mcp_extension(&host.world, extension);
        }
        // Embedded bytes give native and WASM the same model without a remote fetch.
        let mut import =
            nightshade_gltf::commands::import_gltf_from_bytes(include_bytes!("../assets/fox.glb"))?;
        let prefab = import
            .prefabs
            .first()
            .cloned()
            .ok_or("Fox asset has no scene")?;
        let (_middle, reach) = nightshade_prefab::queries::prefab_reach(&prefab, &import.meshes);
        let fox_scale = 0.65 / reach.max(0.001);
        let fox_floor = -nightshade_prefab::queries::prefab_bounds(&prefab, &import.meshes)
            .map(|(low, _)| low.y)
            .unwrap_or(0.)
            * fox_scale;
        let animations = import.animations.clone();
        let skins = import.skins.clone();
        {
            let parts = nightshade_prefab::resources::prefab_parts(&mut host.world.resources);
            let mut spawn = nightshade_prefab::PrefabSpawn {
                storage: &mut host.world.storage,
                parts,
            };
            nightshade_prefab::queue_model_load(&mut spawn, &mut import);
        }
        // Register a shared primitive once. Pools below never grow beyond the bounded event window.
        nightshade_render::commands::mesh_cache::mesh_cache_insert(
            host.world.res_mut(),
            "Cube".into(),
            nightshade_render::data::procedural_meshes::create_cube_mesh(),
        );
        Ok(Self {
            host,
            shared,
            settings,
            boxes: vec![],
            labels: vec![],
            used: 0,
            labels_used: 0,
            materials: BTreeMap::new(),
            fox_asset: FoxAsset {
                prefab,
                animations,
                skins,
            },
            foxes: vec![],
            fox_scale,
            fox_floor,
            #[cfg(not(target_arch = "wasm32"))]
            scene_catalogue_at: web_time::Instant::now() - std::time::Duration::from_secs(1),
            label_eye: glm::Vec3::zeros(),
            camera_zoom_offset: glm::Vec3::zeros(),
            camera_reframe: 0,
            label_forward: glm::vec3(0., 0., -1.),
            label_pixel_ratio: 1.,
            camera: CameraPose {
                yaw: 0.6,
                pitch: 0.35,
                distance: 4.,
                target: [0.; 3],
            },
        })
    }
    fn ensure_fox(&mut self, index: usize) {
        if index < self.foxes.len() {
            return;
        }
        let parts = nightshade_prefab::resources::prefab_parts(&mut self.host.world.resources);
        let mut spawn = nightshade_prefab::PrefabSpawn {
            storage: &mut self.host.world.storage,
            parts,
        };
        let root = nightshade_prefab::commands::spawn_prefab_with_skins(
            &mut spawn,
            &self.fox_asset.prefab,
            &self.fox_asset.animations,
            &self.fox_asset.skins,
            glm::Vec3::zeros(),
        );
        let player = spawn
            .storage
            .get_mut::<AnimationPlayer>(root)
            .expect("embedded fox animation");
        player.current_clip = Some(
            player
                .clips
                .iter()
                .position(|c| c.name.to_lowercase().contains("run"))
                .unwrap_or(0),
        );
        player.playing = true;
        player.looping = true;
        player.speed = 0.;
        let nodes: Vec<_> = player.node_index_to_entity.values().copied().collect();
        let meshes = nodes
            .into_iter()
            .filter(|e| spawn.storage.has::<RenderMesh>(*e))
            .collect();
        let material = nightshade_render::commands::material_registry::material_registry_insert(
            self.host.world.res_mut(),
            format!("fox-{index}"),
            fox_material(0xffffff, 0.65),
        );
        self.foxes.push(Fox {
            root,
            meshes,
            material,
            tint: (0, 0),
        });
    }
    fn hide_fox(&mut self, index: usize) {
        let fox = &self.foxes[index];
        self.host
            .world
            .storage
            .get_mut::<AnimationPlayer>(fox.root)
            .unwrap()
            .playing = false;
        for entity in std::iter::once(&fox.root).chain(fox.meshes.iter()) {
            self.host
                .world
                .storage
                .set(*entity, Visibility { visible: false });
        }
    }
    fn update_fox(&mut self, index: usize, hop: Hop, cycle: f64, color: u32, opacity: f32) {
        self.ensure_fox(index);
        let root = self.foxes[index].root;
        self.host
            .world
            .storage
            .set(root, Visibility { visible: true });
        let opacity = (opacity.clamp(0., 1.) * 100.).round() as u8;
        if self.foxes[index].tint != (color, opacity) {
            let material = nightshade_render::commands::material_registry::material_registry_insert(
                self.host.world.res_mut(),
                format!("fox-{index}"),
                fox_material(color, opacity as f32 / 100.),
            );
            self.foxes[index].material = material;
            self.foxes[index].tint = (color, opacity);
        }
        let mut position = hop.position;
        position[1] += self.fox_floor;
        self.pose(root, position, [self.fox_scale; 3]);
        // Face along the lane even when an event is held or the next box is behind.
        self.host
            .world
            .storage
            .get_mut::<LocalTransform>(root)
            .unwrap()
            .rotation = glm::quat_angle_axis(std::f32::consts::FRAC_PI_2, &glm::vec3(0., 1., 0.));
        let player = self
            .host
            .world
            .storage
            .get_mut::<AnimationPlayer>(root)
            .unwrap();
        player.playing = true;
        player.current_clip=player.clips.iter().position(|clip|clip.name.eq_ignore_ascii_case("Run"));
        if let Some(clip) = player.current_clip.and_then(|i| player.clips.get(i)) {
            player.time = (cycle as f32 * 2.).rem_euclid(clip.duration.max(0.001));
        }
        let fox = &self.foxes[index];
        for entity in &fox.meshes {
            self.host
                .world
                .storage
                .set(*entity, Visibility { visible: true });
            self.host
                .world
                .storage
                .set(*entity, MaterialRef::new(fox.material));
        }
    }
    fn material(&mut self, color: u32) -> MaterialId {
        if let Some(id) = self.materials.get(&color) {
            return *id;
        }
        let [r, g, b] = crate::model::rgb_channels(color);
        let id = nightshade_render::commands::material_registry::material_registry_insert(
            self.host.world.res_mut(),
            format!("music-{color:06x}"),
            Material {
                base_color: [r, g, b, 1.],
                unlit: true,
                ..Default::default()
            },
        );
        self.materials.insert(color, id);
        id
    }
    fn pose(&mut self, entity: Entity, position: [f32; 3], scale: [f32; 3]) {
        self.host.world.storage.set(
            entity,
            LocalTransform {
                translation: glm::Vec3::from(position),
                scale: glm::Vec3::from(scale),
                ..Default::default()
            },
        );
        self.host
            .world
            .storage
            .set(entity, Visibility { visible: true });
    }
    fn box_at(&mut self, position: [f32; 3], scale: [f32; 3], color: u32) {
        if self.used >= 2304 {
            return;
        }
        let material = self.material(color);
        if self.used == self.boxes.len() {
            let entity = self.host.world.storage.spawn((
                Name("Music box".into()),
                RenderMesh::new("Cube"),
                MaterialRef::new(material),
                BoundingVolume::from_mesh_type("Cube"),
                LocalTransform::default(),
                GlobalTransform::default(),
                Visibility { visible: true },
            ));
            nightshade_render::commands::mesh_state::mesh_state_mark_entity_added(
                self.host.world.res_mut(),
                entity,
            );
            self.boxes.push(entity);
        }
        let entity = self.boxes[self.used];
        self.used += 1;
        self.pose(entity, position, scale);
        self.host
            .world
            .storage
            .set(entity, MaterialRef::new(material));
    }
    fn label(&mut self, text: String, position: [f32; 3], color: u32) {
        if self.labels_used >= 192 {
            return;
        }
        let [r, g, b] = crate::model::rgb_channels(color);
        if self.labels_used == self.labels.len() {
            let index = self.host.world.res_mut::<TextState>().cache.add_text(&text);
            let entity = self.host.world.storage.spawn((
                Name("Music axis label".into()),
                Text {
                    billboard: true,
                    ..Text::new(index)
                },
                LocalTransform::default(),
                GlobalTransform::default(),
                Visibility { visible: true },
            ));
            self.labels.push(Label {
                entity,
                text: String::new(),
            });
        }
        let label = &mut self.labels[self.labels_used];
        self.labels_used += 1;
        let entity = label.entity;
        let component = self.host.world.storage.get_mut::<Text>(entity).unwrap();
        let index = component.text_index;
        component.properties = TextProperties {
            font_size: 20.,
            alignment: nightshade_text::contract::TextAlignment::Center,
            color: glm::vec4(r, g, b, 1.),
            ..Default::default()
        };
        if label.text != text {
            component.dirty = true;
            label.text = text.clone();
            self.host
                .world
                .res_mut::<TextState>()
                .cache
                .set_text(index, text);
        }
        let scale = label_scale_for_camera(
            position,
            self.label_eye,
            self.label_forward,
            self.host.renderer().surface_config.height,
        );
        self.pose(entity, position, [scale * self.label_pixel_ratio; 3]);
    }
    fn update(&mut self) {
        self.used = 0;
        self.labels_used = 0;
        let frame = Frame::read(&self.shared, &self.settings);
        self.label_pixel_ratio = frame.visual.label_pixel_ratio;
        if self.camera_reframe != frame.visual.camera_reframe {
            self.camera_zoom_offset = glm::Vec3::zeros();
            self.camera_reframe = frame.visual.camera_reframe;
        }
        if let Some((s, cycle)) = frame.projected() {
            let live = s;
            let overview = frame.visual.timeline != crate::model::Timeline::Live;
            let s = if overview { frame.recorded().map(|v| v.0).unwrap_or_else(|| live.clone()) } else { live.clone() };
            let offset = frame.history.as_ref().map_or(0., |h| h.lock().unwrap().offset);
            let session_cycle = offset + cycle;
            let end = frame.history.as_ref().map_or(session_cycle, |h| h.lock().unwrap().end.max(session_cycle)).ceil().max(1.);
            let range = frame.visual.timeline.range(end);
            let time_x = |time: f64| if let Some((start, end)) = range { ((time - start) / (end - start) * 18. - 9.) as f32 } else { ((time - cycle) * 3. - 6.) as f32 };
            let depth = s.lanes.len().saturating_sub(1) as f32 * 1.6;
            let mut pose = self.camera;
            // Fit determines the initial view, not a minimum zoom distance.
            pose.distance *= (depth * 1.2 + 15.).max(19.2) / 4.;
            pose.pitch = (pose.pitch + 0.4).clamp(0.15, 1.4);
            pose.target[1] += 1.7;
            pose.target[2] += depth * 0.5;
            pose.target = (glm::Vec3::from(pose.target) + self.camera_zoom_offset).into();
            if frame.visual.orbit {
                pose.yaw += (cycle as f32) * 0.18;
            }
            // The viewer host accepts relative camera changes; this music stage owns
            // an absolute framing that also accounts for expanded named-part lanes.
            use nightshade_camera_controller::contract::PanOrbitCamera;
            let camera = self
                .host
                .world
                .storage
                .query_ref::<&PanOrbitCamera>()
                .iter()
                .next()
                .map(|(e, _)| e);
            if let Some(camera) = camera {
                let orbit = self
                    .host
                    .world
                    .storage
                    .get_mut::<PanOrbitCamera>(camera)
                    .unwrap();
                orbit.radius = pose.distance;
                orbit.target_radius = pose.distance;
                orbit.yaw = pose.yaw;
                orbit.target_yaw = pose.yaw;
                orbit.pitch = pose.pitch;
                orbit.target_pitch = pose.pitch;
                orbit.focus = glm::Vec3::from(pose.target);
                orbit.target_focus = orbit.focus;
                let (translation, rotation) =
                    nightshade_camera_controller::contract::compute_pan_orbit_transform(
                        orbit.focus,
                        orbit.yaw,
                        orbit.pitch,
                        orbit.radius,
                    );
                self.label_eye = translation;
                self.label_forward = glm::normalize(&(glm::Vec3::from(pose.target) - translation));
                self.host.world.storage.set(
                    camera,
                    LocalTransform {
                        translation,
                        rotation,
                        ..Default::default()
                    },
                );
            }
            let mut previous_song=None;
            for (i, lane) in s.lanes.iter().enumerate() {
                let song=crate::dj_stage::song_index(&lane.id);
                let group=song.and_then(|song|frame.dj_stage.as_ref().and_then(|stage|stage.lock().unwrap().groups.get(&song).cloned()));
                // Song lanes occupy only their actual interval on the shared
                // timeline. Outside it, leave the background completely empty.
                let (left,right)=group.as_ref().map_or((-9.,9.),|group|(
                    time_x(group.start).max(-9.),time_x(group.end).min(9.)
                ));
                if right<=left {continue;}
                if let (Some(song),Some(group))=(song,group.as_ref()) {
                    if previous_song!=Some(song) {
                        self.label(format!("{} · {} · {}",song+1,group.title,if group.active{format!("{:.0}%",group.gain*100.)}else{"played".into()}),[left-0.7,0.75,i as f32*1.6],0xdce9f7);
                        previous_song=Some(song);
                    }
                }
                let color = lane
                    .parts
                    .first()
                    .map(|p| crate::model::rgb_color(p.color))
                    .unwrap_or(COLORS[i % 8]);
                self.box_at([(left+right)*0.5, 0., i as f32 * 1.6], [right-left, 0.035, 0.7], 0x203449);
                self.label(
                    lane.display_name().chars().take(24).collect(),
                    [left-0.7, 0.1, i as f32 * 1.6],
                    color,
                );
            }            // X = time relative to the sounding playhead; Y = MIDI pitch; Z = named part.
            self.box_at([0., -0.1, -1.1], [18., 0.025, 0.025], 0x7f9dbb);
            self.box_at([-9., 2., -1.1], [0.025, 4.2, 0.025], 0x7f9dbb);
            self.label(if overview { "Session / cycles" } else { "Time / cycles" }.into(), [0., -0.55, -1.1], 0xc0d4e8);
            self.label("Pitch / MIDI".into(), [-9., 4.6, -1.1], 0xc0d4e8);
            for note in (36..=108).step_by(24) {
                let y = pitch_height(Some(note as f64));
                self.box_at([-9., y, -1.1], [0.18, 0.018, 0.025], 0x7f9dbb);
                self.label(
                    format!("C{} / {note}", note / 12 - 1),
                    [-9.8, y, -1.1],
                    0x91aac4,
                );
            }
            let first_tick = if let Some((start, _)) = range { start as i64 } else { cycle.floor() as i64 - 2 };
            let last_tick = if overview { end as i64 } else { cycle.floor() as i64 + 6 };
            let step = if overview { ((last_tick - first_tick + 7) / 8).max(1) as usize } else { 1 };
            for tick in (first_tick..=last_tick).step_by(step) {
                let x = time_x(tick as f64);
                if !(-9.0..=9.0).contains(&x) {
                    continue;
                }
                self.box_at([x, -0.1, -1.1], [0.025, 0.15, 0.025], 0x7f9dbb);
                self.label(tick.to_string(), [x, -0.35, -1.1], 0x91aac4);
            }
            for e in &s.events {
                let Some(lane) = s.lanes.iter().position(|l| l.id == e.lane) else {
                    continue;
                };
                let age = e.cycle - if overview { session_cycle } else { cycle };
                if !overview && !(-2.0..=6.0).contains(&age) {
                    continue;
                }
                let (onset, duration) = if let Some((start, end)) = range {
                    let onset = e.cycle.max(start);
                    let finish = (e.cycle + e.duration).min(end);
                    if finish < onset { continue; }
                    (onset, (finish - onset) / (end - start) * 18.)
                } else { (e.cycle, e.duration * 3.) };
                let length = (duration as f32).clamp(0.025, 18.);
                let active = age <= 0. && age + e.duration > 0.;
                self.box_at(
                    [
                        time_x(onset) + length / 2.,
                        pitch_height(e.pitch),
                        lane as f32 * 1.6,
                    ],
                    [
                        length,
                        if e.rest {
                            0.025
                        } else if active {
                            0.04
                        } else {
                            0.025
                        },
                        0.34,
                    ],
                    crate::model::lane_event_color(e, &s.lanes[lane], lane),
                );
            }
            let playhead = time_x(if overview { session_cycle } else { cycle });
            self.box_at([playhead, 2., depth * 0.5], [0.025, 4.4, 0.025], 0xffffff);
            self.box_at(
                [playhead, 0.02, depth * 0.5],
                [0.025, 0.025, depth + 0.9],
                0xffffff,
            );
            // Reuse skeletons when a filter or a new score changes the visible lanes.
            let mut dancers=0;
            for (index, lane) in s.lanes.iter().enumerate() {
                let live_index = live.lanes.iter().position(|l| l.id == lane.id);

                let dancer=dancers;dancers+=1;
                self.ensure_fox(dancer);
                let name = lane
                    .parts
                    .first()
                    .filter(|_| lane.parts.len() == 1)
                    .map(|part| part.name.clone())
                    .unwrap_or_else(|| lane.display_name());
                self.host
                    .world
                    .storage
                    .set(self.foxes[dancer].root, Name(format!("{name} · fox dancer")));
                if let Some((mut hop, color)) = live_index.and_then(|i| fox_hop(&live, cycle, i)) {
                    hop.position[2] = index as f32 * 1.6;
                    if overview { hop.position[0] = time_x(session_cycle + (hop.position[0] as f64 + 6.) / 3.); }
                    self.update_fox(dancer, hop, cycle, color, frame.visual.fox_opacity);
                } else {
                    let color = lane
                        .parts
                        .first()
                        .map(|p| crate::model::rgb_color(p.color))
                        .unwrap_or(COLORS[index % COLORS.len()]);
                    self.update_fox(
                        dancer,
                        Hop {
                            position: [
                                crate::dj_stage::song_index(&lane.id)
                                    .and_then(|song| frame.dj_stage.as_ref().and_then(|stage| {
                                        let stage=stage.lock().unwrap();
                                        stage.groups.get(&song).map(|group|time_x(session_cycle.clamp(group.start,group.end)))
                                    }))
                                    .unwrap_or(playhead),
                                0.12,
                                index as f32 * 1.6,
                            ],
                        },
                        cycle,
                        color,
                        frame.visual.fox_opacity,
                    );
                    let player=self.host.world.storage.get_mut::<AnimationPlayer>(self.foxes[dancer].root).unwrap();
                    player.current_clip=player.clips.iter().position(|clip|clip.name.eq_ignore_ascii_case("Survey"));
                    player.time=0.;
                }
            }
            for index in dancers..self.foxes.len() {
                self.hide_fox(index);
            }
        } else {
            for index in 0..self.foxes.len() {
                self.hide_fox(index);
            }
        }
        for entity in &self.boxes[self.used..] {
            self.host
                .world
                .storage
                .set(*entity, Visibility { visible: false });
        }
        for label in &self.labels[self.labels_used..] {
            self.host
                .world
                .storage
                .set(label.entity, Visibility { visible: false });
        }
    }
}
// Screen-space label sizing uses the label's own view depth, not orbit radius.
fn label_scale_for_camera(
    position: [f32; 3],
    eye: glm::Vec3,
    forward: glm::Vec3,
    height: u32,
) -> f32 {
    let depth = glm::dot(&(glm::Vec3::from(position) - eye), &forward).max(0.05);
    depth * 2. * std::f32::consts::FRAC_PI_8.tan() / height.max(1) as f32 * 70.
}
fn pitch_height(pitch: Option<f64>) -> f32 {
    0.2 + ((pitch.unwrap_or(48.) - 36.) / 12.).clamp(0., 8.) as f32 * 0.6
}

#[derive(Debug)]
struct Hop {
    position: [f32; 3],
}
fn fox_hop(s: &music_link::Snapshot, cycle: f64, lane_index: usize) -> Option<(Hop, u32)> {
    if s.transport.as_ref().is_some_and(|t|t.paused){return None;}
    let lane = s.lanes.get(lane_index)?;
    let mut events: Vec<_> = s
        .events
        .iter()
        .filter(|e| e.lane == lane.id && !e.rest)
        .collect();
    // One landing per chord: keep its highest note rather than whichever
    // voice happened to receive the first onset ID.
    events.sort_by(|a, b| {
        a.cycle
            .total_cmp(&b.cycle)
            .then_with(|| pitch_height(b.pitch).total_cmp(&pitch_height(a.pitch)))
            .then(a.id.cmp(&b.id))
    });
    events.dedup_by(|a, b| (a.cycle - b.cycle).abs() < 0.00001);
    let index = events.iter().rposition(|e| e.cycle <= cycle)?;
    let a = events[index];
    let b = events.get(index + 1).copied().unwrap_or(a);
    // Keep the fox planted while the current note sounds. Lookahead only
    // supplies a landing; it must not pull the fox off a held note early.
    let note_end=a.cycle+a.duration;
    let gap=(b.cycle-note_end).max(0.);
    let flight=gap.min(0.125);
    let phase=if b.cycle>a.cycle && flight>=0.03 && cycle>=note_end {
        ((cycle-(b.cycle-flight))/flight).clamp(0.,1.) as f32
    } else {0.};
    if cycle>=note_end && phase<=0. {return None;}    let point = |e: &music_link::Event| {
        [
            (e.cycle - cycle) as f32 * 3. - 6. + (e.duration as f32 * 3.).clamp(0.08, 18.) / 2.,
            pitch_height(e.pitch) + 0.04,
            lane_index as f32 * 1.6,
        ]
    };
    let from = if gap>0.125 && phase>0. {[-6.,0.12,lane_index as f32*1.6]}else{point(a)};
    let to = point(b);
    let mut position = std::array::from_fn(|i| from[i] + (to[i] - from[i]) * phase);
    position[1] += 4. * phase * (1. - phase) * 0.85;
    Some((Hop { position }, crate::model::lane_event_color(a, lane, lane_index)))
}
pub(crate) fn fox_focus_target(s: &music_link::Snapshot, cycle: f64) -> Option<[f32; 3]> {
    let hop = s
        .lanes
        .iter()
        .enumerate()
        .find_map(|(index, _)| fox_hop(s, cycle, index))?
        .0;
    Some([
        hop.position[0],
        hop.position[1] - 1.7,
        hop.position[2] - s.lanes.len().saturating_sub(1) as f32 * 0.8,
    ])
}
fn fox_material(color: u32, opacity: f32) -> Material {
    let [r, g, b] = crate::model::rgb_channels(color);
    Material {
        base_color: [r, g, b, opacity],
        alpha_mode: if opacity < 1. {
            nightshade_render::data::material::AlphaMode::Blend
        } else {
            nightshade_render::data::material::AlphaMode::Opaque
        },
        unlit: true,
        double_sided: true,
        ..Default::default()
    }
}
impl ViewportHost for Stage {
    fn renderer(&self) -> &WgpuRenderer {
        self.host.renderer()
    }
    fn renderer_mut(&mut self) -> &mut WgpuRenderer {
        self.host.renderer_mut()
    }
    fn render(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        self.update();
        #[cfg(not(target_arch = "wasm32"))]
        if self.settings.lock().unwrap().agent_port.is_some()
            && self.scene_catalogue_at.elapsed() >= std::time::Duration::from_millis(500)
        {
            // The viewer normally indexes imported models. Register Rustel's
            // generated entities too so MCP can discover the actual stage.
            let mut entities = self.boxes.clone();
            entities.extend(self.labels.iter().map(|label| label.entity));
            for fox in &self.foxes {
                entities.push(fox.root);
                entities.extend(fox.meshes.iter().copied());
            }
            nightshade_viewer_core::register_generated_scene_entities(
                &mut self.host.world,
                &entities,
            );
            self.scene_catalogue_at = web_time::Instant::now();
        }
        self.host.render()
    }
    fn set_camera(&mut self, pose: CameraPose) {
        self.camera = pose;
    }
    fn set_camera_with_zoom_anchor(&mut self, pose: CameraPose, anchor: Option<[f32; 3]>) {
        if let Some(anchor) = anchor {
            let frame = Frame::read(&self.shared, &self.settings);
            if let Some((snapshot, cycle)) = frame.projected() {
                let depth = snapshot.lanes.len().saturating_sub(1) as f32 * 1.6;
                let fit = (depth * 1.2 + 15.).max(19.2) / 4.;
                let yaw = pose.yaw
                    + if frame.visual.orbit {
                        cycle as f32 * 0.18
                    } else {
                        0.
                    };
                let pitch = (pose.pitch + 0.4).clamp(0.15, 1.4);
                let shift = gpui_nightshade::input::zoom_anchor_shift(
                    self.camera.distance * fit,
                    pose.distance * fit,
                    yaw,
                    pitch,
                    std::f32::consts::FRAC_PI_4,
                    anchor,
                );
                self.camera_zoom_offset += glm::Vec3::from(shift);
            }
        }
        self.camera = pose;
    }
    fn request_pick(&mut self, x: u32, y: u32) {
        self.host.request_pick(x, y);
    }
    fn poll_pick(&mut self) -> Option<Option<u32>> {
        self.host.poll_pick()
    }
    fn continuous(&self) -> bool {
        true
    }
    fn resize(&mut self, width: u32, height: u32) -> Result<(), Box<dyn std::error::Error>> {
        self.host.resize(width, height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zoom_keeps_label_pixel_size_stable() {
        let position = [6., 0., -8.];
        let projection = glm::perspective(1., std::f32::consts::FRAC_PI_4, 0.001, 1000.);
        for eye in [glm::vec3(0., 0., 10.), glm::vec3(0., 0., 0.04)] {
            let scale = label_scale_for_camera(position, eye, glm::vec3(0., 0., -1.), 480);
            let bottom =
                projection * glm::vec4(position[0] - eye.x, -eye.y, position[2] - eye.z, 1.);
            let top =
                projection * glm::vec4(position[0] - eye.x, scale - eye.y, position[2] - eye.z, 1.);
            let pixels = (top.y / top.w - bottom.y / bottom.w) * 240.;
            assert!(
                (pixels - 70.).abs() < 0.01,
                "label shrank to {pixels} pixels"
            );
        }
    }
    #[test]
    fn expanded_const_lane_keeps_idle_fox_color() {
        let color = music_link::named_color("bass");
        let snapshot = music_link::Snapshot {
            lanes: vec![music_link::Lane {
                id: "#0".into(),
                parts: vec![music_link::NamedPart {
                    name: "bass".into(),
                    color,
                    helper: false,
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let expanded = snapshot.visual_lanes(&["#0".into()], "");
        assert_eq!(expanded.lanes[0].parts[0].color, color);
        assert_eq!(expanded.lanes[0].parts[0].name, "bass");
    }
    #[test]
    fn fox_lands_above_the_highest_chord_note_and_hops_on_the_audio_clock() {
        let s = music_link::Snapshot {
            lanes: vec![music_link::Lane {
                id: "#0".into(),
                ..Default::default()
            }],
            events: vec![
                music_link::Event {
                    id: 1,
                    lane: "#0".into(),
                    cycle: 0.,
                    duration: 0.25,
                    pitch: Some(60.),
                    ..crate::model::test_event()
                },
                music_link::Event {
                    id: 2,
                    lane: "#0".into(),
                    cycle: 1.,
                    duration: 0.25,
                    pitch: Some(72.),
                    ..crate::model::test_event()
                },
            ],
            ..Default::default()
        };
        let mut s = s;
        let mut chord_top = s.events[0].clone();
        chord_top.id = 99;
        chord_top.pitch = Some(67.);
        s.events.push(chord_top);
        let a = fox_hop(&s, 0., 0).unwrap().0;
        assert!((a.position[1] - pitch_height(Some(67.)) - 0.04).abs() < 0.0001);
        assert_eq!(a.position[2], 0.);
        let mut paused=s.clone();paused.transport=Some(music_link::TransportState{paused:true,view_cycle:None});
        assert!(fox_hop(&paused,0.,0).is_none(),"paused transport uses the idle pose");
        assert!(fox_hop(&s,0.5,0).is_none(),"resting fox leaves the old note");
        assert!(fox_hop(&s,1.5,0).is_none(),"finished lane is idle");
        let mut held=s.clone();
        for event in &mut held.events {if event.cycle==0. {event.duration=1.;}}
        let held_pose=fox_hop(&held,0.9375,0).unwrap().0;
        assert!((held_pose.position[1]-a.position[1]).abs()<0.0001,"lookahead cannot lift a fox off a held note");
        let mut short_gap=held.clone();
        for event in &mut short_gap.events {if event.cycle==0. {event.duration=0.875;}}
        assert!(fox_hop(&short_gap,0.9375,0).unwrap().0.position[1]>a.position[1],"a real gap permits hopping between note tops");
        let mid = fox_hop(&s, 0.9375, 0).unwrap().0;
        let b = fox_hop(&s, 1., 0).unwrap().0;
        assert!((mid.position[1] - (0.12 + b.position[1]) / 2. - 0.85).abs() < 0.0001);
        assert!((b.position[1] - pitch_height(Some(72.)) - 0.04).abs() < 0.0001);
        assert_eq!(
            fox_hop(&s, 0.9375, 0).unwrap().0.position,
            mid.position,
            "same audio clock gives the same jump"
        );
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod gpu_tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    #[test]
    #[ignore = "Requires a Vulkan adapter; writes target/stage-smoke.png"]
    fn nightshade_fox_skin_and_axes_render_and_freeze_on_pause() {
        let source =
            "const melody=note(\"c4 e4 g4\"); const bass=note(\"c2 g2\"); $: stack(melody,bass);";
        let start = source.find("c4").unwrap();
        let mut snapshot = music_link::Snapshot {
            version: 1,
            session: "stage-test".into(),
            source: source.into(),
            cps: 0.5,
            cycle: 0.1,
            transport: Some(music_link::TransportState {
                paused: true,
                view_cycle: Some(0.1),
            }),
            lanes: vec![music_link::Lane {
                id: "#0".into(),
                label: "Melody".into(),
                ..Default::default()
            }],
            events: (0..8)
                .map(|i| music_link::Event {
                    id: i,
                    lane: "#0".into(),
                    cycle: i as f64 * 0.5,
                    duration: 0.4,
                    pitch: Some(60. + (i % 3) as f64 * 4.),
                    context: vec![(start, start + 2)],
                    ..crate::model::test_event()
                })
                .collect(),
            ..Default::default()
        };
        snapshot.lanes.push(music_link::Lane {
            id: "#1".into(),
            label: "Bass".into(),
            ..Default::default()
        });
        let bass_start = source.find("c2").unwrap();
        let bass: Vec<_> = snapshot
            .events
            .iter()
            .cloned()
            .map(|mut event| {
                event.id += 100;
                event.lane = "#1".into();
                event.cycle += 0.125;
                event.pitch = event.pitch.map(|p| p - 24.);
                event.context = vec![(bass_start, bass_start + 2)];
                event
            })
            .collect();
        snapshot.events.extend(bass);
        let shared: Shared = Arc::new(Mutex::new(crate::state::State::default()));
        shared.lock().unwrap().receive_snapshot(snapshot.clone());
        let settings = Arc::new(Mutex::new(crate::model::Visual::default()));
        settings.lock().unwrap().session = "stage-test".into();
        let mut stage = pollster::block_on(Stage::build(
            shared.clone(),
            settings,
            wgpu::Backends::VULKAN,
            960,
            640,
        ))
        .unwrap();
        shared.lock().unwrap().receive_snapshot(snapshot.clone());
        for _ in 0..10 {
            stage.render().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        // The original constructor queues music settings afterward; they must
        // be active by the stage frames used for display.
        let render = stage
            .host
            .world
            .res::<nightshade_render::data::config::RenderSettings>();
        assert!(!render.show_sky);
        assert!(!render.bloom_enabled);
        assert!(!render.ssao_enabled);
        assert!(matches!(
            render.atmosphere,
            nightshade_render::data::config::Atmosphere::None
        ));
        // Nightshade evaluates skinned joints on the GPU and freezes CPU joint
        // transforms. Verify the extracted GPU pose clock, not those bind poses.
        let pose = |stage: &Stage| {
            stage
                .host
                .world
                .res::<nightshade_render::data::config::RendererState>()
                .render_animation
                .pose_runtime
                .clone()
        };
        assert_eq!(stage.foxes.len(), 2);
        assert_ne!(stage.foxes[0].material, stage.foxes[1].material);
        assert_eq!(
            stage.foxes[0].tint,
            (
                crate::model::rgb_color(music_link::named_color("melody")),
                65
            )
        );
        assert_eq!(
            stage.foxes[1].tint,
            (crate::model::rgb_color(music_link::named_color("bass")), 65)
        );
        for fox in &stage.foxes {
            assert!(fox.meshes.iter().all(|entity| {
                stage
                    .host
                    .world
                    .storage
                    .get::<MaterialRef>(*entity)
                    .unwrap()
                    .id
                    == fox.material
            }));
        }
        assert!(
            stage
                .host
                .world
                .storage
                .query_ref::<&nightshade_render::components::Skin>()
                .iter()
                .count()
                > 0,
            "Fox must be skinned"
        );
        let before = pose(&stage);
        let mut later = snapshot.clone();
        later.cycle = 0.35;
        later.transport.as_mut().unwrap().view_cycle = Some(0.35);
        // A paused transport intentionally uses the idle pose. Exercise a
        // playing score before checking that returning to pause stays stable.
        later.transport.as_mut().unwrap().paused = false;
        shared.lock().unwrap().receive_snapshot(later.clone());
        stage.render().unwrap();
        let after = pose(&stage);
        assert!(
            !before.is_empty(),
            "GPU skeletal animation must be extracted"
        );
        assert_ne!(before, after, "skeletal pose must advance with the score");
        later.transport.as_mut().unwrap().paused = true;
        shared.lock().unwrap().receive_snapshot(later);
        stage.render().unwrap();
        let paused = pose(&stage);
        stage.render().unwrap();
        assert_eq!(
            paused,
            pose(&stage),
            "pause must freeze skeleton and root motion"
        );
        assert!(stage.labels.iter().any(|l| l.text == "Session / cycles"));
        assert!(stage.labels.iter().any(|l| l.text == "Pitch / MIDI"));
        let renderer = stage.renderer();
        let mut ring = gpui_nightshade::presentation::readback::ReadbackRing::new(
            &renderer.device,
            960,
            640,
            0,
            renderer.surface_format,
            gpui_nightshade::presentation::AlphaMode::Opaque,
            2,
        )
        .unwrap();
        ring.enqueue(
            &renderer.device,
            &renderer.queue,
            renderer.external_output.as_ref().unwrap(),
            0,
        )
        .unwrap();
        renderer
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        let rgba = ring.take_latest().unwrap().rgba;
        // The selected focus-plane point must stay beneath an off-center pinch,
        // using the stage's actual framing rather than the UI's relative radius.
        let anchor = [0.78, 0.28, 960. / 640.];
        let camera_state = |stage: &Stage| {
            let orbit = stage
                .host
                .world
                .storage
                .query_ref::<&nightshade_camera_controller::contract::PanOrbitCamera>()
                .iter()
                .next()
                .unwrap()
                .1;
            (orbit.focus, orbit.yaw, orbit.pitch, orbit.radius)
        };
        let (focus, yaw, pitch, radius) = camera_state(&stage);
        let (_, rotation) = nightshade_camera_controller::contract::compute_pan_orbit_transform(
            focus, yaw, pitch, radius,
        );
        let right = glm::quat_rotate_vec3(&rotation, &glm::vec3(1., 0., 0.));
        let up = glm::quat_rotate_vec3(&rotation, &glm::vec3(0., 1., 0.));
        let span = radius * (std::f32::consts::FRAC_PI_4 * 0.5).tan();
        let point = focus
            + right * ((2. * anchor[0] - 1.) * span * anchor[2])
            + up * ((1. - 2. * anchor[1]) * span);
        let mut zoomed = stage.camera;
        zoomed.distance *= 0.6;
        stage.set_camera_with_zoom_anchor(zoomed, Some(anchor));
        for _ in 0..2 {
            stage.render().unwrap();
            let (focus, yaw, pitch, radius) = camera_state(&stage);
            let (eye, rotation) =
                nightshade_camera_controller::contract::compute_pan_orbit_transform(
                    focus, yaw, pitch, radius,
                );
            let up = glm::quat_rotate_vec3(&rotation, &glm::vec3(0., 1., 0.));
            let clip = glm::perspective(anchor[2], std::f32::consts::FRAC_PI_4, 0.001, 1000.)
                * glm::look_at(&eye, &focus, &up)
                * glm::vec4(point.x, point.y, point.z, 1.);
            assert!((0.5 + clip.x / clip.w * 0.5 - anchor[0]).abs() < 0.001);
            assert!((0.5 - clip.y / clip.w * 0.5 - anchor[1]).abs() < 0.001);
        }
        stage.settings.lock().unwrap().camera_reframe += 1;
        stage.render().unwrap();
        assert_eq!(
            stage.camera_zoom_offset,
            glm::Vec3::zeros(),
            "Fit/Fox framing resets pinch offset"
        );
        stage.camera.distance = 0.04;
        stage.render().unwrap();
        let radius = stage
            .host
            .world
            .storage
            .query_ref::<&nightshade_camera_controller::contract::PanOrbitCamera>()
            .iter()
            .next()
            .unwrap()
            .1
            .radius;
        assert!(
            radius < 0.5,
            "camera must zoom closer than the former limit"
        );
        image::save_buffer(
            "target/stage-smoke.png",
            &rgba,
            960,
            640,
            image::ColorType::Rgba8,
        )
        .unwrap();
        assert!(
            rgba.chunks_exact(4)
                .filter(|p| p[0] > 100 || p[1] > 100 || p[2] > 100)
                .count()
                > 500,
            "stage must contain visible geometry and text"
        );
    }
}
