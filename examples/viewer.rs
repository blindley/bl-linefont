//! A window that shows sample text as line segments (`wgpu` `LineList`), converting TrueType
//! fonts with bl-linefont on startup. Built on the `chad` crate (winit + wgpu).
//!
//! ```text
//! cargo run --release --example viewer -- MyFont.ttf
//! cargo run --release --example viewer -- A.ttf B.ttf --text "Hello\nWorld" --size 80 --guides
//! ```
//!
//! Options: `--text S` (use `\n` for a new line), `--text-file PATH`, `--size PX` (height of
//! one line), `--guides`, and the converter settings `--tolerance T`, `--line-gap EM` and
//! `--metrics hhea|typo|win`. `--centerline` shows the middle of each stroke instead of its
//! outline (tune with `--resolution PX` and `--prune R`).
//!
//! Controls: Right / Space = next font, Left = previous font, mouse wheel or +/- = zoom,
//! left-drag = pan, G = line-box and baseline guides, R = reset the view, Esc = quit.

use std::sync::OnceLock;

use bl_linefont::{Centerline, LineFont, MetricsSource, Options};
use chad::winit::dpi::PhysicalPosition;
use chad::winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use chad::winit::keyboard::{KeyCode, PhysicalKey};
use chad::{wgpu, ChadApp, Config, Ctx, RedrawMode, RenderContext};
use wgpu::util::DeviceExt;

const DEFAULT_TEXT: &str = "The quick brown fox jumps over the lazy dog.\n\
PACK MY BOX WITH FIVE DOZEN LIQUOR JUGS!\n\
0123456789  !\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~";

const MARGIN_PX: f32 = 32.0;
const TOP_MARGIN_PX: f32 = 72.0; // room for the font-name label above the text
const LABEL_SIZE_PX: f32 = 22.0;
const LABEL_Y_PX: f32 = 18.0;
const MSAA_SAMPLES: u32 = 4;

// Colors as sRGB; converted to linear when the target format is sRGB.
const BACKGROUND: [f32; 4] = [0.075, 0.08, 0.10, 1.0];
const TEXT_COLOR: [f32; 4] = [0.93, 0.94, 0.96, 1.0];
const GUIDE_COLOR: [f32; 4] = [0.22, 0.32, 0.50, 1.0];
const LABEL_COLOR: [f32; 4] = [0.98, 0.78, 0.32, 1.0];

const SHADER: &str = r#"
struct Uniforms {
    viewport: vec2<f32>,  // render target size in pixels
    offset: vec2<f32>,    // pixel position of the text-space origin
    scale: f32,           // pixels per line height
    pad0: f32,
    pad1: f32,
    pad2: f32,
    color: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

// Text space: line heights, y grows downward.
@vertex
fn vs_main(@location(0) pos: vec2<f32>) -> @builtin(position) vec4<f32> {
    let p = pos * u.scale + u.offset;
    return vec4<f32>(p.x / u.viewport.x * 2.0 - 1.0, 1.0 - p.y / u.viewport.y * 2.0, 0.0, 1.0);
}

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return u.color;
}
"#;

// ------------------------------------------------------------------ command line

struct Settings {
    fonts: Vec<LineFont>,
    text: String,
    size: f32,
    guides: bool,
}

static SETTINGS: OnceLock<Settings> = OnceLock::new();

const USAGE: &str = "usage: viewer FONT.ttf [FONT.ttf ...] [--text S | --text-file PATH] \
[--size PX] [--guides] [--tolerance T] [--line-gap EM] [--metrics hhea|typo|win] \
[--centerline [--resolution PX] [--prune R]]";

fn parse_args() -> Result<Settings, String> {
    let mut paths = Vec::new();
    let mut text = DEFAULT_TEXT.to_string();
    let mut size = 56.0f32;
    let mut guides = false;
    let mut options = Options::default();

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if !arg.starts_with("--") {
            paths.push(arg);
            continue;
        }
        if arg == "--guides" {
            guides = true;
            continue;
        }
        if arg == "--centerline" {
            options.centerline.get_or_insert_with(Centerline::default);
            continue;
        }
        let value = args.next().ok_or(format!("{arg} needs a value"))?;
        match arg.as_str() {
            "--text" => text = value.replace("\\n", "\n").replace("\\t", "\t"),
            "--text-file" => {
                text = std::fs::read_to_string(&value).map_err(|e| format!("{value}: {e}"))?
            }
            "--size" => size = value.parse().map_err(|_| format!("bad --size {value:?}"))?,
            "--tolerance" => {
                options.tolerance = value
                    .parse()
                    .map_err(|_| format!("bad --tolerance {value:?}"))?
            }
            "--line-gap" => {
                options.line_gap_em = Some(
                    value
                        .parse()
                        .map_err(|_| format!("bad --line-gap {value:?}"))?,
                )
            }
            "--resolution" => {
                options
                    .centerline
                    .get_or_insert_with(Centerline::default)
                    .resolution = value
                    .parse()
                    .map_err(|_| format!("bad --resolution {value:?}"))?
            }
            "--prune" => {
                options
                    .centerline
                    .get_or_insert_with(Centerline::default)
                    .prune = value
                    .parse()
                    .map_err(|_| format!("bad --prune {value:?}"))?
            }
            "--metrics" => {
                options.metrics = value.parse::<MetricsSource>().map_err(|e| e.to_string())?
            }
            other => return Err(format!("unknown option {other}")),
        }
    }
    if paths.is_empty() {
        return Err("no font files given".to_string());
    }
    if !(size.is_finite() && size > 0.0) {
        return Err("--size must be greater than zero".to_string());
    }

    // The library does the work: each .ttf is converted to line segments right here.
    let fonts = paths
        .iter()
        .map(|path| LineFont::from_ttf_file(path, &options).map_err(|e| format!("{path}: {e}")))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Settings {
        fonts,
        text,
        size,
        guides,
    })
}

// ----------------------------------------------------------------------- helpers

fn bytes_of(floats: &[f32]) -> Vec<u8> {
    floats.iter().flat_map(|f| f.to_ne_bytes()).collect()
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Colors are written as sRGB; an sRGB render target expects linear values from the shader.
fn for_format(color: [f32; 4], format: wgpu::TextureFormat) -> [f32; 4] {
    if format.is_srgb() {
        [
            srgb_to_linear(color[0]),
            srgb_to_linear(color[1]),
            srgb_to_linear(color[2]),
            color[3],
        ]
    } else {
        color
    }
}

fn font_label(font: &LineFont, index: usize, count: usize) -> String {
    let p = &font.parameters;
    let name = [p.family.as_deref(), p.subfamily.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
    let name = if name.is_empty() {
        "font".to_string()
    } else {
        name
    };
    let file = p.source_font.as_deref().unwrap_or("?");
    let position = if count > 1 {
        format!("{}/{}  ", index + 1, count)
    } else {
        String::new()
    };
    format!("{position}{name}  ({file})")
}

/// Horizontal lines at the top of every line box and at every baseline.
fn guide_vertices(font: &LineFont, width: f32, line_count: usize) -> Vec<f32> {
    let width = width.max(1.0);
    let mut v = Vec::new();
    for line in 0..line_count {
        for y in [line as f32, line as f32 + font.metrics.baseline] {
            v.extend_from_slice(&[0.0, y, width, y]);
        }
    }
    let bottom = line_count as f32;
    v.extend_from_slice(&[0.0, bottom, width, bottom]);
    v
}

// --------------------------------------------------------------------- rendering

/// Line segments uploaded to the GPU (`None` when there is nothing to draw).
struct Lines {
    buffer: Option<wgpu::Buffer>,
    vertex_count: u32,
}

impl Lines {
    fn new(device: &wgpu::Device, vertices: &[f32]) -> Self {
        let buffer = (!vertices.is_empty()).then(|| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("lines"),
                contents: &bytes_of(vertices),
                usage: wgpu::BufferUsages::VERTEX,
            })
        });
        Lines {
            buffer,
            vertex_count: (vertices.len() / 2) as u32,
        }
    }
}

/// One font: its sample text, guides and name label, ready to draw.
struct Slot {
    label: String,
    text: Lines,
    guides: Lines,
    label_lines: Lines,
}

/// One draw "layer": its own uniforms (transform and color), since every draw in a pass
/// sees the buffer contents as of submit time.
struct Layer {
    buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

#[derive(Clone, Copy)]
struct View {
    size: f32, // pixels per line height, in window (logical) pixels
    offset: (f32, f32),
}

impl View {
    fn initial(size: f32) -> Self {
        View {
            size,
            offset: (MARGIN_PX, TOP_MARGIN_PX),
        }
    }

    fn zoom_about(&mut self, factor: f32, cx: f32, cy: f32) {
        self.size *= factor;
        self.offset.0 = cx - (cx - self.offset.0) * factor;
        self.offset.1 = cy - (cy - self.offset.1) * factor;
    }
}

struct Renderer {
    pipeline: wgpu::RenderPipeline,
    layers: [Layer; 3], // guides, text, label
    slots: Vec<Slot>,
    msaa: Option<(wgpu::TextureView, (u32, u32))>,
}

impl Renderer {
    fn new(ctx: &impl RenderContext, settings: &Settings) -> Self {
        let device = ctx.device();
        let format = ctx.format();

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viewer-shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viewer-bind-group-layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viewer-pipeline-layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viewer-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 8,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2],
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                count: MSAA_SAMPLES,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
        });

        let make_layer = || {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("viewer-uniforms"),
                size: 48,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("viewer-bind-group"),
                layout: &bind_group_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            });
            Layer { buffer, bind_group }
        };
        let layers = [make_layer(), make_layer(), make_layer()];

        // The label is drawn with the first font so it looks the same for every font.
        let ui_font = &settings.fonts[0];
        let count = settings.fonts.len();
        let slots = settings
            .fonts
            .iter()
            .enumerate()
            .map(|(i, font)| {
                let layout = font.layout_text(&settings.text);
                let label = font_label(font, i, count);
                Slot {
                    text: Lines::new(device, &layout.vertices),
                    guides: Lines::new(
                        device,
                        &guide_vertices(font, layout.width, layout.line_count),
                    ),
                    label_lines: Lines::new(device, &ui_font.layout_text(&label).vertices),
                    label,
                }
            })
            .collect();

        Renderer {
            pipeline,
            layers,
            slots,
            msaa: None,
        }
    }

    fn set_layer(
        &self,
        ctx: &impl RenderContext,
        layer: usize,
        viewport: (u32, u32),
        offset: (f32, f32),
        scale: f32,
        color: [f32; 4],
    ) {
        let c = for_format(color, ctx.format());
        let data = [
            viewport.0 as f32,
            viewport.1 as f32,
            offset.0,
            offset.1,
            scale,
            0.0,
            0.0,
            0.0,
            c[0],
            c[1],
            c[2],
            c[3],
        ];
        ctx.queue()
            .write_buffer(&self.layers[layer].buffer, 0, &bytes_of(&data));
    }

    /// Draw the font in `slot` into `view`. `pixel_ratio` is physical pixels per logical pixel.
    fn render(
        &mut self,
        ctx: &impl RenderContext,
        view: &wgpu::TextureView,
        slot: usize,
        state: &View,
        show_guides: bool,
        pixel_ratio: f32,
    ) {
        let device = ctx.device();
        let size = ctx.size();

        // (Re)create the multisampled target when the window size changes.
        if self.msaa.as_ref().map(|(_, s)| *s) != Some(size) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("viewer-msaa"),
                size: wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: MSAA_SAMPLES,
                dimension: wgpu::TextureDimension::D2,
                format: ctx.format(),
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            self.msaa = Some((
                texture.create_view(&wgpu::TextureViewDescriptor::default()),
                size,
            ));
        }
        let msaa_view = &self.msaa.as_ref().expect("created above").0;

        let off = (state.offset.0 * pixel_ratio, state.offset.1 * pixel_ratio);
        self.set_layer(ctx, 0, size, off, state.size * pixel_ratio, GUIDE_COLOR);
        self.set_layer(ctx, 1, size, off, state.size * pixel_ratio, TEXT_COLOR);
        // The font name is pinned to the top of the window whatever the pan and zoom.
        self.set_layer(
            ctx,
            2,
            size,
            (MARGIN_PX * pixel_ratio, LABEL_Y_PX * pixel_ratio),
            LABEL_SIZE_PX * pixel_ratio,
            LABEL_COLOR,
        );

        let bg = for_format(BACKGROUND, ctx.format());
        let clear = wgpu::Color {
            r: f64::from(bg[0]),
            g: f64::from(bg[1]),
            b: f64::from(bg[2]),
            a: 1.0,
        };

        let slot = &self.slots[slot];
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("viewer-frame"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("viewer-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: msaa_view,
                    depth_slice: None,
                    resolve_target: Some(view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);

            let mut draw = |layer: usize, lines: &Lines| {
                if let Some(buffer) = &lines.buffer {
                    pass.set_bind_group(0, &self.layers[layer].bind_group, &[]);
                    pass.set_vertex_buffer(0, buffer.slice(..));
                    pass.draw(0..lines.vertex_count, 0..1);
                }
            };
            if show_guides {
                draw(0, &slot.guides);
            }
            draw(1, &slot.text);
            draw(2, &slot.label_lines);
        }
        ctx.queue().submit(std::iter::once(encoder.finish()));
    }
}

// ---------------------------------------------------------------------------- app

struct Viewer {
    renderer: Renderer,
    initial_size: f32,
    view: View,
    current: usize,
    guides: bool,
    cursor: PhysicalPosition<f64>,
    dragging: bool,
}

impl Viewer {
    fn switch(&mut self, ctx: &Ctx, step: isize) {
        let count = self.renderer.slots.len() as isize;
        self.current = (self.current as isize + step).rem_euclid(count) as usize;
        ctx.window.set_title(&format!(
            "linefont viewer - {}",
            self.renderer.slots[self.current].label
        ));
    }

    fn zoom_at_cursor(&mut self, ctx: &Ctx, factor: f32) {
        let scale = ctx.scale_factor();
        let (x, y) = (
            (self.cursor.x / scale) as f32,
            (self.cursor.y / scale) as f32,
        );
        self.view.zoom_about(factor, x, y);
    }

    fn zoom_at_center(&mut self, ctx: &Ctx, factor: f32) {
        let (w, h) = ctx.size();
        let scale = ctx.scale_factor() as f32;
        self.view
            .zoom_about(factor, w as f32 / scale / 2.0, h as f32 / scale / 2.0);
    }
}

impl ChadApp for Viewer {
    fn init(ctx: &mut Ctx) -> Result<Self, String> {
        let settings = SETTINGS.get().ok_or("settings were not initialised")?;
        let renderer = Renderer::new(ctx, settings);
        ctx.window
            .set_title(&format!("linefont viewer - {}", renderer.slots[0].label));
        Ok(Viewer {
            renderer,
            initial_size: settings.size,
            view: View::initial(settings.size),
            current: 0,
            guides: settings.guides,
            cursor: PhysicalPosition::new(0.0, 0.0),
            dragging: false,
        })
    }

    fn event(&mut self, ctx: &mut Ctx, event: &WindowEvent) {
        match event {
            WindowEvent::CloseRequested => ctx.exit(),
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let PhysicalKey::Code(code) = event.physical_key else {
                    return;
                };
                match code {
                    KeyCode::Escape => ctx.exit(),
                    KeyCode::ArrowRight | KeyCode::Space if !event.repeat => self.switch(ctx, 1),
                    KeyCode::ArrowLeft if !event.repeat => self.switch(ctx, -1),
                    KeyCode::Equal | KeyCode::NumpadAdd => self.zoom_at_center(ctx, 1.1),
                    KeyCode::Minus | KeyCode::NumpadSubtract => self.zoom_at_center(ctx, 1.0 / 1.1),
                    KeyCode::KeyG if !event.repeat => self.guides = !self.guides,
                    KeyCode::KeyR if !event.repeat => self.view = View::initial(self.initial_size),
                    _ => return,
                }
                ctx.request_redraw();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0,
                };
                self.zoom_at_cursor(ctx, 1.1f32.powf(lines));
                ctx.request_redraw();
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                self.dragging = *state == ElementState::Pressed;
            }
            WindowEvent::CursorMoved { position, .. } => {
                if self.dragging {
                    let scale = ctx.scale_factor();
                    self.view.offset.0 += ((position.x - self.cursor.x) / scale) as f32;
                    self.view.offset.1 += ((position.y - self.cursor.y) / scale) as f32;
                    ctx.request_redraw();
                }
                self.cursor = *position;
            }
            _ => {}
        }
    }

    fn update(&mut self, _ctx: &mut Ctx) {}

    fn frame(&mut self, ctx: &mut Ctx, view: &wgpu::TextureView) {
        let pixel_ratio = ctx.scale_factor() as f32;
        self.renderer.render(
            ctx,
            view,
            self.current,
            &self.view,
            self.guides,
            pixel_ratio,
        );
    }
}

fn main() {
    let settings = match parse_args() {
        Ok(settings) => settings,
        Err(message) => {
            eprintln!("error: {message}\n{USAGE}");
            std::process::exit(2);
        }
    };
    let _ = SETTINGS.set(settings);

    let config = Config {
        title: "linefont viewer".into(),
        size: (1280, 480),
        redraw: RedrawMode::OnDemand,
        ..Default::default()
    };
    if let Err(e) = chad::run::<Viewer>(config) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
