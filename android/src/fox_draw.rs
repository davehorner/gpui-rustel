//! Small unlit compatibility pass for the Android prototype. Nightshade owns the
//! camera, imported mesh, CPU animation and palette; this pass does GPU blending.
use gpui_nightshade::{host::WgpuRenderer, wgpu};
use nightshade::ecs::Entity;
use nightshade_render::data::{config::RendererState, geometry::SkinnedVertex};
use wgpu::util::DeviceExt;

pub struct FoxDraw {
    pipeline: wgpu::RenderPipeline,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    camera: wgpu::Buffer,
    palette: wgpu::Buffer,
    bindings: wgpu::BindGroup,
    depth: wgpu::TextureView,
    count: u32,
    entity: Entity,
    material: u32,
}

impl FoxDraw {
    pub fn new(
        r: &WgpuRenderer,
        vertices: &[SkinnedVertex],
        indices: &[u32],
        entity: Entity,
        material: u32,
    ) -> Self {
        let vertices = r
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Android Fox vertices"),
                contents: bytemuck::cast_slice(vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let count = indices.len() as u32;
        let indices = r
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Android Fox indices"),
                contents: bytemuck::cast_slice(indices),
                usage: wgpu::BufferUsages::INDEX,
            });
        let camera = r.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Android Fox camera"),
            size: 80,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let palette = r.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Android Fox palette columns"),
            size: 256 * 64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = r
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Android Fox bindings"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });
        let bindings = r.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Android Fox bindings"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: camera.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: palette.as_entire_binding(),
                },
            ],
        });
        let shader = r.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Android unlit Fox"),
            source: wgpu::ShaderSource::Wgsl(include_str!("fox_draw.wgsl").into()),
        });
        let pipeline_layout = r
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Android Fox layout"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
        let pipeline = r
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Android unlit Fox"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<SkinnedVertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &[
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x3,
                                offset: 0,
                                shader_location: 0,
                            },
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Uint32x4,
                                offset: std::mem::offset_of!(SkinnedVertex, joint_indices) as u64,
                                shader_location: 1,
                            },
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x4,
                                offset: std::mem::offset_of!(SkinnedVertex, joint_weights) as u64,
                                shader_location: 2,
                            },
                        ],
                    }],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: r.surface_format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            });
        let depth = r
            .device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("Android Fox depth"),
                size: wgpu::Extent3d {
                    width: 640,
                    height: 360,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default());
        Self {
            pipeline,
            vertices,
            indices,
            camera,
            palette,
            bindings,
            depth,
            count,
            entity,
            material,
        }
    }

    pub fn draw(
        &self,
        r: &WgpuRenderer,
        state: &RendererState,
    ) -> Result<(), Box<dyn std::error::Error>> {
        if !state
            .render_skinned_dynamic_state
            .get(&self.entity)
            .is_some_and(|entry| entry.visible != 0)
        {
            return Ok(());
        }
        let Some(skin_index) = state
            .render_skinning
            .cache
            .entity_skin_indices
            .get(&self.entity)
        else {
            return Ok(());
        };
        let skin = &state.render_skinning.cache.skin_data[*skin_index as usize];
        if skin.joint_count > 256 {
            return Err("Prototype Fox palette exceeds 256 joints".into());
        }
        let mut columns = Vec::<[f32; 4]>::new();
        for joint in 0..skin.joint_count {
            let matrix = state.render_skinning.bone_transforms
                [(skin.base_bone_index + joint) as usize]
                * state.render_skinning.cache.inverse_bind_matrices
                    [(skin.base_ibm_index + joint) as usize];
            for column in 0..4 {
                columns.push([
                    matrix[(0, column)],
                    matrix[(1, column)],
                    matrix[(2, column)],
                    matrix[(3, column)],
                ]);
            }
        }
        let color = state
            .render_materials
            .entries
            .get(self.material as usize)
            .map_or([0.12, 0.95, 0.82, 1.], |entry| entry.material.base_color);
        let mut uniforms = state.view_projection.to_vec();
        uniforms.push(color);
        r.queue
            .write_buffer(&self.camera, 0, bytemuck::cast_slice(&uniforms));
        r.queue
            .write_buffer(&self.palette, 0, bytemuck::cast_slice(&columns));
        let output = r
            .external_output
            .as_ref()
            .ok_or("Missing native output")?
            .create_view(&Default::default());
        let mut encoder = r.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Android unlit Fox"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &output,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bindings, &[]);
            pass.set_vertex_buffer(0, self.vertices.slice(..));
            pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.count, 0, 0..1);
        }
        r.queue.submit([encoder.finish()]);
        Ok(())
    }
}
