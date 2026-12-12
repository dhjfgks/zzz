//! 写入后检查矢量图的基本结构。只读内存中的文本，不加载外部资源，也不执行脚本。

use quick_xml::{Reader, events::Event};
use std::path::Path;

pub(super) fn feedback(
    path: &Path,
    body: &str,
    mut ack: String,
    display: String,
    vision: bool,
) -> crate::ToolOutcome {
    let mut outcome = crate::ToolOutcome::ok(display);
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
    {
        return outcome.with_context(ack);
    }
    // 写入已经完成，预览失败只改变反馈，不把成功的文件操作判为失败。
    let checked = if body.len() > 2 * 1024 * 1024 {
        Err("skipped (over 2 MiB).")
    } else {
        check(body)
    };
    ack.push_str("\nSVG check: ");
    ack.push_str(checked.unwrap_or_else(|reason| reason));
    if vision
        && checked.is_ok()
        && let Some(png) = preview(body)
    {
        outcome.image = Some(zeroth_media::images::remember_attachment(
            path,
            &png,
            "image/png",
        ));
        ack.push_str(" Static vector preview attached. Compare it with the request and correct visible defects. Preview alone is not a pass.");
    } else {
        ack.push_str(" Not visually verified. For visual work, fix defects, render the latest file and inspect the raster with read if supported.");
    }
    outcome.with_context(ack)
}

/// 只处理静态矢量图。拒绝外部资源、需要字体的文字、递归引用和高开销效果，
/// 避免把缺少图层的预览当作成品。画布最长边限制为 768 像素。
pub(super) fn preview(body: &str) -> Option<Vec<u8>> {
    use resvg::{tiny_skia, usvg};
    if body.len() > 256 * 1024 {
        return None;
    }
    let mut reader = Reader::from_str(body);
    for _ in 0..4096 {
        match reader.read_event().ok()? {
            Event::Start(tag) | Event::Empty(tag) => {
                if matches!(
                    tag.local_name().as_ref(),
                    b"text"
                        | b"image"
                        | b"use"
                        | b"script"
                        | b"foreignObject"
                        | b"filter"
                        | b"pattern"
                        | b"animate"
                        | b"animateTransform"
                        | b"animateMotion"
                        | b"set"
                        | b"mask"
                        | b"marker"
                ) {
                    return None;
                }
            }
            Event::DocType(_) => return None,
            Event::Eof => {
                let options = usvg::Options {
                    image_href_resolver: usvg::ImageHrefResolver {
                        resolve_data: Box::new(|_, _, _| None),
                        resolve_string: Box::new(|_, _| None),
                    },
                    ..Default::default()
                };
                let tree = usvg::Tree::from_str(body, &options).ok()?;
                let size = tree.size();
                let scale = (768.0 / size.width().max(size.height())).min(1.0);
                let pixels = |v: f32| (v * scale).ceil().clamp(1., 768.) as u32;
                let mut canvas =
                    tiny_skia::Pixmap::new(pixels(size.width()), pixels(size.height()))?;
                resvg::render(
                    &tree,
                    tiny_skia::Transform::from_scale(scale, scale),
                    &mut canvas.as_mut(),
                );
                return canvas.encode_png().ok();
            }
            _ => {}
        }
    }
    None
}

pub(super) fn check(body: &str) -> Result<&'static str, &'static str> {
    let mut reader = Reader::from_str(body);
    let mut depth = 0usize;
    let mut root = false;
    loop {
        let event = reader
            .read_event()
            .map_err(|_| "malformed or mismatched tags.")?;
        match &event {
            Event::Start(tag) | Event::Empty(tag) => {
                if depth == 0 {
                    if root || tag.local_name().as_ref() != b"svg" {
                        return Err("expected a single svg root.");
                    }
                    root = true;
                }
                for (index, attr) in tag.attributes().enumerate() {
                    if index >= 256 {
                        return Err("skipped (attribute limit).");
                    }
                    attr.map_err(|_| "invalid attributes.")?;
                }
                if matches!(event, Event::Start(_)) {
                    depth += 1;
                    if depth > 256 {
                        return Err("skipped (nesting limit).");
                    }
                }
            }
            Event::End(_) => depth = depth.checked_sub(1).ok_or("unexpected closing tag.")?,
            Event::Text(text) if depth == 0 && !text.iter().all(u8::is_ascii_whitespace) => {
                return Err("text outside svg root.");
            }
            Event::CData(_) | Event::GeneralRef(_) if depth == 0 => {
                return Err("content outside svg root.");
            }
            Event::Eof if !root || depth != 0 => return Err("missing or unclosed svg root."),
            Event::Eof => return Ok("svg root and tag balance OK."),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_structure_without_claiming_visual_success() {
        for bad in [
            "",
            "<html/>",
            "<svg><g></svg>",
            "<svg>",
            "<svg/><svg/>",
            "<svg bad/>",
            "<svg/>extra",
        ] {
            assert!(check(bad).is_err(), "{bad}");
        }
        assert!(check("<!-- icon --><svg><path d='M0 0'/></svg>").is_ok());
        assert_eq!(
            feedback(Path::new("note.md"), "", "ok".into(), String::new(), true)
                .context
                .unwrap(),
            "ok"
        );
    }

    #[test]
    fn raster_is_bounded_and_contains_the_drawn_pixels() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="2048" height="1024"><rect width="2048" height="1024" fill="red"/></svg>"#;
        let image = image::load_from_memory(&preview(svg).unwrap())
            .unwrap()
            .to_rgba8();
        assert_eq!(image.dimensions(), (768, 384));
        assert_eq!(image.get_pixel(200, 200).0, [255, 0, 0, 255]);
        for tag in ["image", "text", "use", "filter", "script"] {
            assert!(preview(&svg.replace("<rect", &format!("<{tag}"))).is_none());
        }
    }

    #[test]
    fn only_complete_vision_reads_include_the_preview() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("x.svg"),r#"<svg xmlns="http://www.w3.org/2000/svg" width="60" height="40"><circle r="10"/></svg>"#).unwrap();
        let read =
            |vision, args: &str| super::super::run_read_in(args, vision, None, Some(dir.path()));
        let args = r#"{"path":"x.svg"}"#;
        let result = read(Some(true), args);
        assert!(result.output.contains("circle") && result.image.is_some());
        assert!(read(Some(false), args).image.is_none());
        assert!(read(None, args).image.is_none());
        assert!(
            read(Some(true), r#"{"path":"x.svg","limit":1}"#)
                .image
                .is_none()
        );
    }

    #[test]
    fn writing_then_repairing_an_svg_refreshes_model_feedback() {
        let dir = tempfile::tempdir().unwrap();
        let result =
            super::super::run_write_in(r#"{"path":"a.SVG","content":"<svg>"}"#, Some(dir.path()));
        assert!(result.ok && result.context.unwrap().contains("unclosed"));
        let fixed = super::super::run_edit_in(
            r#"{"path":"a.SVG","old_string":"<svg>","new_string":"<svg/>"}"#,
            Some(dir.path()),
        );
        assert!(
            fixed.ok
                && fixed
                    .context
                    .unwrap()
                    .contains("tag balance OK. Not visually verified")
        );
    }
}
