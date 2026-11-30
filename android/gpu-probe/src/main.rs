use wgpu::util::DeviceExt;

const SHADERS: &str = "../../../vendor/gpui-nightshade/upstream/nightshade/crates/plugins/draw/";

fn main() {
    struct Logger;
    impl log::Log for Logger {
        fn enabled(&self, _: &log::Metadata) -> bool {
            true
        }
        fn log(&self, record: &log::Record) {
            if record.level() <= log::Level::Warn
                || record.target().starts_with("wgpu_hal::vulkan::device")
            {
                eprintln!("{} {}: {}", record.level(), record.target(), record.args());
            }
        }
        fn flush(&self) {}
    }
    static LOGGER: Logger = Logger;
    log::set_logger(&LOGGER).unwrap();
    log::set_max_level(log::LevelFilter::Debug);
    pollster::block_on(run());
}

async fn run() {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "matrix".into());
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = instance.request_adapter(&Default::default()).await.unwrap();
    println!("adapter: {:?}", adapter.get_info());
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_features: if mode == "indirect" {
                wgpu::Features::IMMEDIATES
            } else {
                wgpu::Features::empty()
            },
            required_limits: wgpu::Limits {
                max_storage_buffers_per_shader_stage: 8,
                max_immediate_size: if mode == "indirect" { 8 } else { 0 },
                ..Default::default()
            },
            ..Default::default()
        })
        .await
        .unwrap();
    if mode == "indirect" {
        indirect_fixture(&device, &queue);
        return;
    }
    let original = include_str!(
        "../../../vendor/gpui-nightshade/upstream/nightshade/crates/plugins/draw/nightshade-wgpu-shading/src/shaders/skinning_compute.wgsl"
    );
    let variant;
    let source = match mode.as_str() {
        "flat" => {
            "@group(0) @binding(0) var<storage,read> a: array<f32>; @group(0) @binding(3) var<storage,read_write> o: array<f32>; @compute @workgroup_size(1) fn main() { for(var i=0u;i<16u;i++) { o[i] = a[i]; } }"
        }
        "constant" | "copy" | "direct" | "columns" => {
            let body = match mode.as_str() {
                "copy" => "joint_matrices[0] = bone_transforms[0].transform;",
                "direct" => {
                    "joint_matrices[0] = bone_transforms[0].transform * inverse_bind_matrices[0];"
                }
                "constant" => {
                    "joint_matrices[0] = mat4x4<f32>(vec4<f32>(2.,0.,0.,0.),vec4<f32>(0.,3.,0.,0.),vec4<f32>(0.,0.,4.,0.),vec4<f32>(5.,6.,7.,1.));"
                }
                _ => {
                    "for(var c = 0u; c < 4u; c++) { joint_matrices[0][c] = bone_transforms[0].transform[c]; }"
                }
            };
            variant = format!(
                "{} @compute @workgroup_size(1) fn main() {{ {body} }}",
                original.split("@compute").next().unwrap()
            );
            &variant
        }
        "matrix" => original,
        "animation" => include_str!(
            "../../../vendor/gpui-nightshade/upstream/nightshade/crates/plugins/draw/nightshade-wgpu-geometry/src/shaders/animation_compute.wgsl"
        ),
        "hiz" => include_str!(
            "../../../vendor/gpui-nightshade/upstream/nightshade/crates/plugins/draw/nightshade-wgpu-shading/src/shaders/hiz_spd.wgsl"
        ),
        "culling" => {
            variant = format!("{}\n{}",
                include_str!("../../../vendor/gpui-nightshade/upstream/nightshade/crates/plugins/draw/nightshade-wgpu-shading/src/shaders/cull_common.wgsl").lines().filter(|l| !l.starts_with('#')).collect::<Vec<_>>().join("\n"),
                include_str!("../../../vendor/gpui-nightshade/upstream/nightshade/crates/plugins/draw/nightshade-wgpu-geometry/src/shaders/mesh_culling.wgsl").lines().filter(|l| !l.starts_with('#')).collect::<Vec<_>>().join("\n"));
            &variant
        }
        _ => panic!("unknown mode: {mode}"),
    };
    println!("creating {mode} pipeline (shader root {SHADERS})");
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(&mode),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let entries: Vec<_> = (0..4)
        .map(|binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage {
                    read_only: binding != 3,
                },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        })
        .collect();
    let group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &entries,
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(&group_layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(&mode),
        layout: if ["animation", "culling", "hiz"].contains(&mode.as_str()) {
            None
        } else {
            Some(&layout)
        },
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    println!("pipeline created");
    if mode == "animation" {
        animation_fixture(&device, &queue, &pipeline);
        return;
    }
    if ["culling", "hiz"].contains(&mode.as_str()) {
        return;
    }
    let a: [f32; 16] = [
        2., 0., 0., 0., 0., 3., 0., 0., 0., 0., 4., 0., 5., 6., 7., 1.,
    ];
    let b: [f32; 16] = [
        0., 1., 0., 0., -1., 0., 0., 0., 0., 0., 2., 0., 3., 2., 1., 1.,
    ];
    let skin: [u32; 4] = [1, 0, 0, 0];
    let buffer = |label, data: &[u8]| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: data,
            usage: wgpu::BufferUsages::STORAGE,
        })
    };
    let bones = buffer("bones", bytemuck::cast_slice(&a));
    let inverse = buffer("inverse", bytemuck::cast_slice(&b));
    let skins = buffer("skins", bytemuck::cast_slice(&skin));
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("output"),
        size: 64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: 64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let entries: Vec<_> = [&bones, &inverse, &skins, &output]
        .into_iter()
        .enumerate()
        .map(|(binding, b)| wgpu::BindGroupEntry {
            binding: binding as u32,
            resource: b.as_entire_binding(),
        })
        .collect();
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &entries,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(1, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, 64);
    queue.submit([encoder.finish()]);
    readback
        .slice(..)
        .map_async(wgpu::MapMode::Read, |result| result.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let mapped = readback.slice(..).get_mapped_range();
    let result: &[f32] = bytemuck::cast_slice(&mapped);
    let expected = if ["matrix", "direct"].contains(&mode.as_str()) {
        [
            0., 3., 0., 0., -2., 0., 0., 0., 0., 0., 8., 0., 11., 12., 11., 1.,
        ]
    } else {
        a
    };
    println!("expected: {expected:?}\nactual: {result:?}");
    assert_eq!(result, &expected, "GPU result differs from CPU reference");
    println!("PASS");
}

fn indirect_fixture(device: &wgpu::Device, queue: &wgpu::Queue) {
    let module = unsafe {
        device.create_shader_module_trusted(
            wgpu::ShaderModuleDescriptor {
                label: Some("Original wgpu indirect validator"),
                source: wgpu::ShaderSource::Wgsl(include_str!("validate_draw.wgsl").into()),
            },
            wgpu::ShaderRuntimeChecks::unchecked(),
        )
    };
    let layouts: Vec<_> = (0..3)
        .map(|i| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: i != 2 },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            })
        })
        .collect();
    let groups: Vec<_> = layouts.iter().map(Some).collect();
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &groups,
        immediate_size: 8,
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("Original wgpu indirect validator"),
        layout: Some(&layout),
        module: &module,
        entry_point: Some("main"),
        compilation_options: wgpu::PipelineCompilationOptions {
            constants: &[
                ("supports_indirect_first_instance", 1.),
                ("write_d3d12_special_constants", 0.),
            ],
            zero_initialize_workgroup_memory: false,
            ..Default::default()
        },
        cache: None,
    });
    let args = [1728u32, 1, 0, 0, 0];
    let buffers: Vec<_> = [16, 20, 20]
        .into_iter()
        .map(|size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size,
                usage: wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        })
        .collect();
    queue.write_buffer(&buffers[1], 0, bytemuck::cast_slice(&args));
    let groups: Vec<_> = layouts
        .iter()
        .zip(&buffers)
        .map(|(layout, buffer)| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            })
        })
        .collect();
    for (limit, flags) in [(1728u32, 0u32), (1728, 1 << 31), (1700, 0)] {
        queue.write_buffer(
            &buffers[0],
            0,
            bytemuck::cast_slice(&[1u32 << 31, flags, limit, u32::MAX - 1]),
        );
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 20,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            for (i, group) in groups.iter().enumerate() {
                pass.set_bind_group(i as u32, group, &[]);
            }
            pass.set_immediates(0, bytemuck::cast_slice(&[0u32, 1]));
            pass.dispatch_workgroups(1, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&buffers[2], 0, &readback, 0, 20);
        queue.submit([encoder.finish()]);
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let mapped = readback.slice(..).get_mapped_range();
        let actual: &[u32] = bytemuck::cast_slice(&mapped);
        let expected = if limit == 1728 { args } else { [0; 5] };
        println!("indirect limit={limit} flags={flags:x} expected={expected:?} actual={actual:?}");
        assert_eq!(actual, &expected);
    }
    println!("INDIRECT PASS");
}

fn animation_fixture(device: &wgpu::Device, queue: &wgpu::Queue, pipeline: &wgpu::ComputePipeline) {
    let mut skeleton = vec![0u32, 1, 0, 0];
    skeleton.extend(
        [
            1f32, 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
        ]
        .map(f32::to_bits),
    );
    let mut bone = vec![0u32, u32::MAX, 0, 1, 0, 0, 0, 0];
    bone.extend([5f32, 6., 7., 0., 0., 0., 0., 1., 2., 3., 4., 0.].map(f32::to_bits));
    let channel = [0u32, 0, 0, 2, 0, 1, 0, 0];
    let times = [0f32, 1.];
    let values = [5f32, 6., 7., 0., 7., 8., 9., 0.];
    let clips = [0u32, 1, 0, 0, 0, 0, 0, 0];
    let runtime = [0.5f32, 1.];
    let zero = [0u32; 16];
    let data: [&[u8]; 8] = [
        bytemuck::cast_slice(&skeleton),
        bytemuck::cast_slice(&bone),
        bytemuck::cast_slice(&channel),
        bytemuck::cast_slice(&times),
        bytemuck::cast_slice(&values),
        bytemuck::cast_slice(&zero),
        bytemuck::cast_slice(&clips),
        bytemuck::cast_slice(&runtime),
    ];
    let buffers: Vec<_> = data
        .iter()
        .map(|contents| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            })
        })
        .collect();
    let entries: Vec<_> = buffers
        .iter()
        .enumerate()
        .map(|(binding, b)| wgpu::BindGroupEntry {
            binding: binding as u32,
            resource: b.as_entire_binding(),
        })
        .collect();
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &entries,
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(1, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&buffers[5], 0, &readback, 0, 64);
    queue.submit([encoder.finish()]);
    readback
        .slice(..)
        .map_async(wgpu::MapMode::Read, |r| r.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let mapped = readback.slice(..).get_mapped_range();
    let result: &[f32] = bytemuck::cast_slice(&mapped);
    let expected = [
        2f32, 0., 0., 0., 0., 3., 0., 0., 0., 0., 4., 0., 6., 7., 8., 1.,
    ];
    println!("animation expected: {expected:?}\nanimation actual: {result:?}");
    assert!(
        result
            .iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() < 0.00001)
    );
    println!("ANIMATION PASS");
}
