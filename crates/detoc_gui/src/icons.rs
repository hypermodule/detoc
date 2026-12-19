use egui::load::SizedTexture;
use egui::{ColorImage, Context, Image, TextureHandle, TextureOptions, Vec2};
use png::{ColorType, Decoder, Transformations};
use std::io::Cursor;

pub struct Icons {
    pub source: TextureHandle,
    pub filter: TextureHandle,
    pub log: TextureHandle,
    pub start: TextureHandle,
    pub status_ok: TextureHandle,
    pub status_error: TextureHandle,
    pub asset: TextureHandle,
    pub folder_collapsed: TextureHandle,
    pub folder_expanded: TextureHandle,
    pub aes_key: TextureHandle,
}

impl Icons {
    pub fn load(ctx: &Context) -> Self {
        Self {
            source: load_png_texture(
                ctx,
                "icon_source",
                include_bytes!("../assets/icons/png/cf_src_obj@2x.png"),
            ),
            filter: load_png_texture(
                ctx,
                "icon_filter",
                include_bytes!("../assets/icons/png/filter_ps@2x.png"),
            ),
            log: load_png_texture(
                ctx,
                "icon_log",
                include_bytes!("../assets/icons/png/stdout@2x.png"),
            ),
            start: load_png_texture(
                ctx,
                "icon_start",
                include_bytes!("../assets/icons/png/start@2x.png"),
            ),
            status_ok: load_png_texture(
                ctx,
                "icon_status_ok",
                include_bytes!("../assets/icons/png/passed@2x.png"),
            ),
            status_error: load_png_texture(
                ctx,
                "icon_status_error",
                include_bytes!("../assets/icons/png/fatalerror_obj@2x.png"),
            ),
            asset: load_png_texture(
                ctx,
                "icon_asset",
                include_bytes!("../assets/icons/png/file_obj@2x.png"),
            ),
            folder_collapsed: load_png_texture(
                ctx,
                "icon_folder_collapsed",
                include_bytes!("../assets/icons/png/folder@2x.png"),
            ),
            folder_expanded: load_png_texture(
                ctx,
                "icon_folder_expanded",
                include_bytes!("../assets/icons/png/fldr_obj@2x.png"),
            ),
            aes_key: load_png_texture(
                ctx,
                "icon_aes_key",
                include_bytes!("../assets/icons/png/owned_monitor_obj@2x.png"),
            ),
        }
    }
}

pub fn icon_image(texture: &TextureHandle) -> Image<'static> {
    Image::from_texture(SizedTexture::new(texture.id(), Vec2::splat(16.0)))
}

fn load_png_texture(ctx: &Context, name: &str, png_bytes: &[u8]) -> TextureHandle {
    let mut png_decoder = Decoder::new(Cursor::new(png_bytes));
    png_decoder.set_transformations(Transformations::EXPAND | Transformations::STRIP_16);
    let mut reader = png_decoder
        .read_info()
        .expect("embedded icon PNG header should be valid");

    let buf_size = reader
        .output_buffer_size()
        .expect("embedded icon PNG buffer size should fit");
    let mut raw = vec![0u8; buf_size];
    let frame_info = reader
        .next_frame(&mut raw)
        .expect("embedded icon PNG frame should decode");
    assert_eq!(
        frame_info.color_type,
        ColorType::Rgba,
        "embedded icon PNG '{name}' should be RGBA"
    );

    let pixels = &raw[..frame_info.buffer_size()];
    let color_img = ColorImage::from_rgba_unmultiplied(
        [frame_info.width as usize, frame_info.height as usize],
        pixels,
    );
    ctx.load_texture(name, color_img, TextureOptions::LINEAR)
}
