//! Direct3D 11 drawing: quads into transparent windows.

use std::mem::{size_of, size_of_val};
use windows::core::{s, Interface, Result, PCSTR};
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

use crate::colors::Rgb;

const SHADERS: &str = include_str!("shaders.hlsl");
const MAX_QUADS: usize = 4096;
const AURORA_SIZE: (u32, u32) = (240, 135);

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Quad {
    pub center: [f32; 2],
    pub half: [f32; 2],
    pub turn: [f32; 2],
    pub kind: f32,
    pub parameter: f32,
    pub color: [f32; 4],
    pub extra: [f32; 4],
    pub glow: [f32; 4],
}

#[derive(Clone, Copy)]
pub enum Kind {
    Image = 0,
    Glyphs = 1,
    Line = 2,
    Star = 3,
    Ring = 4,
    Fade = 5,
    Wave = 6,
    Box = 7,
    EdgeLight = 8,
    Aurora = 9,
    Blob = 10,
}

impl Quad {
    pub fn new(kind: Kind, center: [f32; 2], half: [f32; 2], color: Rgb, alpha: f32) -> Self {
        Self {
            center,
            half,
            turn: [1.0, 0.0],
            kind: kind as i32 as f32,
            color: with_alpha(color, alpha),
            extra: [0.0, 0.0, 1.0, 1.0],
            ..Default::default()
        }
    }

    pub fn line(from: [f32; 2], to: [f32; 2], width: f32, color: Rgb, alpha: f32) -> Self {
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        let length = dx.hypot(dy).max(0.001);
        let center = [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0];
        let mut quad = Self::new(Kind::Line, center, [(length + width) / 2.0 + 1.0, width / 2.0 + 1.0], color, alpha);
        quad.turn = [dx / length, dy / length];
        quad.parameter = width / 2.0;
        quad
    }

    pub fn rect([x, y]: [f32; 2], [w, h]: [f32; 2], color: Rgb, alpha: f32) -> Self {
        let mut quad = Self::new(Kind::Fade, [x + w / 2.0, y + h / 2.0], [w / 2.0, h / 2.0], color, alpha);
        quad.glow = quad.color;
        quad
    }
}

pub fn with_alpha([r, g, b]: Rgb, alpha: f32) -> [f32; 4] {
    [r, g, b, alpha]
}

/// Mirrors the constant buffer in shaders.hlsl.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Frame {
    pub size: [f32; 2],
    pub unit: f32,
    pub corner: f32,
    pub body: [f32; 4],
    pub tip: [f32; 4],
    pub light_start: f32,
    pub light_length: f32,
    pub thickness: f32,
    pub calm: f32,
    pub wave_phase: [f32; 2],
    pub glow_size: f32,
    pub time: f32,
    pub aurora_strength: f32,
    pub level: f32,
    pub unused: [f32; 2],
}

#[derive(Clone)]
pub struct Texture {
    view: ID3D11ShaderResourceView,
    pub width: f32,
    pub height: f32,
}

/// Quads in drawing order. Those between two textures share one draw call.
#[derive(Default)]
pub struct Canvas {
    quads: Vec<Quad>,
    batches: Vec<(Option<ID3D11ShaderResourceView>, usize)>,
}

impl Canvas {
    pub fn add(&mut self, quad: Quad) {
        if self.batches.is_empty() {
            self.batches.push((None, 0));
        }
        self.quads.push(quad);
    }

    pub fn add_textured(&mut self, quad: Quad, texture: &Texture) {
        match self.batches.last_mut() {
            Some((view, _)) if view.as_ref() == Some(&texture.view) => {}
            Some((view @ None, _)) => *view = Some(texture.view.clone()),
            _ => self.batches.push((Some(texture.view.clone()), self.quads.len())),
        }
        self.quads.push(quad);
    }
}

pub struct Gpu {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    composition: IDCompositionDevice,
    factory: IDXGIFactory2,
    quad_vertex: ID3D11VertexShader,
    quad_pixel: ID3D11PixelShader,
    screen_vertex: ID3D11VertexShader,
    aurora_pixel: ID3D11PixelShader,
    layout: ID3D11InputLayout,
    quads: ID3D11Buffer,
    frame: ID3D11Buffer,
    blend: ID3D11BlendState,
    sampler: ID3D11SamplerState,
    aurora_target: ID3D11RenderTargetView,
    aurora_view: ID3D11ShaderResourceView,
}

/// Runs a Direct3D "create" call that hands back its object through a pointer.
fn create<T>(call: impl FnOnce(*mut Option<T>) -> Result<()>) -> Result<T> {
    let mut made = None;
    call(&mut made)?;
    made.ok_or_else(|| windows::Win32::Foundation::E_POINTER.into())
}

fn compile(entry: PCSTR, target: PCSTR) -> Result<Vec<u8>> {
    let (mut code, mut errors) = (None, None);
    let bytes = |blob: &ID3DBlob| unsafe {
        std::slice::from_raw_parts(blob.GetBufferPointer() as *const u8, blob.GetBufferSize()).to_vec()
    };
    let result = unsafe {
        D3DCompile(SHADERS.as_ptr().cast(), SHADERS.len(), PCSTR::null(), None, None, entry, target, 1 << 15, 0, &mut code, Some(&mut errors))
    };
    if let (Err(error), Some(errors)) = (&result, &errors) {
        eprintln!("shader: {error} {}", String::from_utf8_lossy(&bytes(errors)));
    }
    result?;
    Ok(code.as_ref().map(bytes).unwrap_or_default())
}

impl Gpu {
    pub fn new() -> Result<Self> {
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_SINGLETHREADED,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let (device, context): (ID3D11Device, ID3D11DeviceContext) = (device.unwrap(), context.unwrap());
            let dxgi: IDXGIDevice = device.cast()?;
            let factory = dxgi.GetAdapter()?.GetParent()?;
            let composition = DCompositionCreateDevice(&dxgi)?;

            let vertex = compile(s!("quadVertex"), s!("vs_5_0"))?;
            let elements: [D3D11_INPUT_ELEMENT_DESC; 5] = std::array::from_fn(|i| D3D11_INPUT_ELEMENT_DESC {
                SemanticName: s!("Q"),
                SemanticIndex: i as u32,
                Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
                InputSlot: 0,
                AlignedByteOffset: 16 * i as u32,
                InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA,
                InstanceDataStepRate: 1,
            });
            let dynamic = |bytes: usize, bind: D3D11_BIND_FLAG| {
                let desc = D3D11_BUFFER_DESC {
                    ByteWidth: bytes as u32,
                    Usage: D3D11_USAGE_DYNAMIC,
                    BindFlags: bind.0 as u32,
                    CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                    ..Default::default()
                };
                create(|out| device.CreateBuffer(&desc, None, Some(out)))
            };
            let mut blend = D3D11_BLEND_DESC::default();
            blend.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let sampler = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            let aurora = target_desc(AURORA_SIZE, DXGI_FORMAT_R16G16B16A16_FLOAT);
            let aurora = create(|out| device.CreateTexture2D(&aurora, None, Some(out)))?;
            let (quad_pixel, screen_vertex, aurora_pixel) = (
                compile(s!("quadPixel"), s!("ps_5_0"))?,
                compile(s!("screenVertex"), s!("vs_5_0"))?,
                compile(s!("auroraPixel"), s!("ps_5_0"))?,
            );
            Ok(Self {
                quad_vertex: create(|out| device.CreateVertexShader(&vertex, None, Some(out)))?,
                quad_pixel: create(|out| device.CreatePixelShader(&quad_pixel, None, Some(out)))?,
                screen_vertex: create(|out| device.CreateVertexShader(&screen_vertex, None, Some(out)))?,
                aurora_pixel: create(|out| device.CreatePixelShader(&aurora_pixel, None, Some(out)))?,
                layout: create(|out| device.CreateInputLayout(&elements, &vertex, Some(out)))?,
                quads: dynamic(MAX_QUADS * size_of::<Quad>(), D3D11_BIND_VERTEX_BUFFER)?,
                frame: dynamic(size_of::<Frame>(), D3D11_BIND_CONSTANT_BUFFER)?,
                blend: create(|out| device.CreateBlendState(&blend, Some(out)))?,
                sampler: create(|out| device.CreateSamplerState(&sampler, Some(out)))?,
                aurora_target: create(|out| device.CreateRenderTargetView(&aurora, None, Some(out)))?,
                aurora_view: create(|out| device.CreateShaderResourceView(&aurora, None, Some(out)))?,
                device,
                context,
                composition,
                factory,
            })
        }
    }

    /// Uploads RGBA pixels, with smaller copies for drawing it at reduced size.
    pub fn texture(&self, width: u32, height: u32, rgba: &[u8]) -> Result<Texture> {
        let desc = D3D11_TEXTURE2D_DESC {
            MipLevels: 0,
            MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
            ..target_desc((width, height), DXGI_FORMAT_R8G8B8A8_UNORM)
        };
        assert_eq!(rgba.len(), (width * height * 4) as usize);
        unsafe {
            let texture = create(|out| self.device.CreateTexture2D(&desc, None, Some(out)))?;
            self.context.UpdateSubresource(&texture, 0, None, rgba.as_ptr().cast(), width * 4, 0);
            let view = create(|out| self.device.CreateShaderResourceView(&texture, None, Some(out)))?;
            self.context.GenerateMips(&view);
            Ok(Texture { view, width: width as f32, height: height as f32 })
        }
    }

    fn write<T: Copy>(&self, buffer: &ID3D11Buffer, data: &[T]) -> Result<()> {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            self.context.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
            std::ptr::copy_nonoverlapping(data.as_ptr().cast::<u8>(), mapped.pData.cast(), size_of_val(data));
            self.context.Unmap(buffer, 0);
        }
        Ok(())
    }

    pub fn draw(&self, target: &ID3D11RenderTargetView, background: [f32; 4], canvas: &Canvas, frame: &Frame) -> Result<()> {
        let count = canvas.quads.len().min(MAX_QUADS);
        self.write(&self.frame, &[*frame])?;
        self.write(&self.quads, &canvas.quads[..count])?;
        let c = &self.context;
        let constants = [Some(self.frame.clone())];
        unsafe {
            c.VSSetConstantBuffers(0, Some(&constants));
            c.PSSetConstantBuffers(0, Some(&constants));
            c.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            if frame.aurora_strength > 0.0 {
                c.PSSetShaderResources(1, Some(&[None]));
                c.OMSetRenderTargets(Some(&[Some(self.aurora_target.clone())]), None);
                c.OMSetBlendState(None, None, u32::MAX);
                c.RSSetViewports(Some(&[viewport(AURORA_SIZE.0 as f32, AURORA_SIZE.1 as f32)]));
                c.IASetInputLayout(None);
                c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                c.VSSetShader(&self.screen_vertex, None);
                c.PSSetShader(&self.aurora_pixel, None);
                c.Draw(3, 0);
            }
            c.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
            c.ClearRenderTargetView(target, &background);
            c.OMSetBlendState(&self.blend, None, u32::MAX);
            c.RSSetViewports(Some(&[viewport(frame.size[0], frame.size[1])]));
            c.IASetInputLayout(&self.layout);
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            c.IASetVertexBuffers(0, 1, Some(&Some(self.quads.clone())), Some(&(size_of::<Quad>() as u32)), Some(&0));
            c.VSSetShader(&self.quad_vertex, None);
            c.PSSetShader(&self.quad_pixel, None);
            c.PSSetShaderResources(1, Some(&[Some(self.aurora_view.clone())]));
            for (i, (view, from)) in canvas.batches.iter().enumerate() {
                let to = canvas.batches.get(i + 1).map_or(count, |next| next.1.min(count));
                if *from < to {
                    c.PSSetShaderResources(0, Some(&[view.clone()]));
                    c.DrawInstanced(4, (to - from) as u32, 0, *from as u32);
                }
            }
        }
        Ok(())
    }

    /// Draws into memory instead of a window and returns RGBA pixels.
    #[cfg(test)]
    pub fn snapshot(&self, background: [f32; 4], canvas: &Canvas, frame: &Frame) -> Result<Vec<u8>> {
        let (width, height) = (frame.size[0] as u32, frame.size[1] as u32);
        let desc = target_desc((width, height), DXGI_FORMAT_R8G8B8A8_UNORM);
        let copy = D3D11_TEXTURE2D_DESC { Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..desc };
        unsafe {
            let texture = create(|out| self.device.CreateTexture2D(&desc, None, Some(out)))?;
            let target = create(|out| self.device.CreateRenderTargetView(&texture, None, Some(out)))?;
            let staging = create(|out| self.device.CreateTexture2D(&copy, None, Some(out)))?;
            self.draw(&target, background, canvas, frame)?;
            self.context.CopyResource(&staging, &texture);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let row = |y: u32| std::slice::from_raw_parts(mapped.pData.cast::<u8>().add((y * mapped.RowPitch) as usize), (width * 4) as usize);
            let pixels = (0..height).flat_map(row).copied().collect();
            self.context.Unmap(&staging, 0);
            Ok(pixels)
        }
    }
}

fn viewport(width: f32, height: f32) -> D3D11_VIEWPORT {
    D3D11_VIEWPORT { Width: width, Height: height, MaxDepth: 1.0, ..Default::default() }
}

fn target_desc((width, height): (u32, u32), format: DXGI_FORMAT) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
        ..Default::default()
    }
}

/// A window's picture. Windows blends it with whatever is behind, pixel by pixel.
pub struct Surface {
    swap_chain: IDXGISwapChain1,
    target: ID3D11RenderTargetView,
    pub size: [f32; 2],
    _composition: (IDCompositionTarget, IDCompositionVisual),
}

impl Surface {
    pub fn new(gpu: &Gpu, window: HWND, width: u32, height: u32) -> Result<Self> {
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width,
            Height: height,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            ..Default::default()
        };
        unsafe {
            let swap_chain: IDXGISwapChain1 = gpu.factory.CreateSwapChainForComposition(&gpu.device, &desc, None)?;
            let buffer: ID3D11Texture2D = swap_chain.GetBuffer(0)?;
            let target = create(|out| gpu.device.CreateRenderTargetView(&buffer, None, Some(out)))?;
            let holder = gpu.composition.CreateTargetForHwnd(window, true)?;
            let visual = gpu.composition.CreateVisual()?;
            visual.SetContent(&swap_chain)?;
            holder.SetRoot(&visual)?;
            gpu.composition.Commit()?;
            Ok(Self { swap_chain, target, size: [width as f32, height as f32], _composition: (holder, visual) })
        }
    }

    /// Does not wait for the screen; the caller paces the frames.
    pub fn draw(&self, gpu: &Gpu, background: [f32; 4], canvas: &Canvas, frame: &Frame) -> Result<()> {
        gpu.draw(&self.target, background, canvas, frame)?;
        unsafe { self.swap_chain.Present(0, DXGI_PRESENT(0)).ok() }
    }
}
