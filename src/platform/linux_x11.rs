use super::{
    AppArgs,
    desktop::{Desktop, hit, input_runs},
};
use crate::model::DockSide;
use std::{thread, time::Duration};
use x11rb::{
    connection::{Connection, RequestConnection},
    protocol::{Event, randr, shape, xproto::*},
    wrapper::ConnectionExt as _,
};

#[derive(Clone, Copy)]
struct Monitor {
    x: i32,
    y: i32,
    width: u16,
    height: u16,
}

fn monitors<C: Connection>(conn: &C, screen: &Screen) -> Vec<Monitor> {
    let mut displays = Vec::new();
    if let Ok(cookie) = randr::get_screen_resources_current(conn, screen.root) {
        if let Ok(resources) = cookie.reply() {
            for crtc in resources.crtcs {
                if let Ok(cookie) = randr::get_crtc_info(conn, crtc, resources.config_timestamp) {
                    if let Ok(info) = cookie.reply() {
                        if info.width > 0 && info.height > 0 && !info.outputs.is_empty() {
                            displays.push(Monitor {
                                x: info.x.into(),
                                y: info.y.into(),
                                width: info.width,
                                height: info.height,
                            });
                        }
                    }
                }
            }
        }
    }
    displays.sort_by_key(|m| (m.x, m.y));
    displays.dedup_by_key(|m| (m.x, m.y, m.width, m.height));
    if displays.is_empty() {
        displays.push(Monitor {
            x: 0,
            y: 0,
            width: screen.width_in_pixels,
            height: screen.height_in_pixels,
        });
    }
    displays
}

/// EWMH work area accounts for panels and docks; fall back to the monitor bounds.
fn work_area<C: Connection>(conn: &C, root: Window, m: Monitor) -> Monitor {
    let read = |name: &[u8]| -> Option<Vec<u32>> {
        let atom = conn.intern_atom(false, name).ok()?.reply().ok()?.atom;
        let property = conn
            .get_property(false, root, atom, AtomEnum::CARDINAL, 0, 4096)
            .ok()?
            .reply()
            .ok()?;
        Some(property.value32()?.collect())
    };
    let desktop = read(b"_NET_CURRENT_DESKTOP")
        .and_then(|v| v.first().copied())
        .unwrap_or(0) as usize;
    if let Some(values) = read(b"_NET_WORKAREA") {
        if let Some(area) = values
            .get(desktop.saturating_mul(4)..)
            .and_then(|v| v.get(..4))
        {
            let top = i64::from(m.y).max(i64::from(area[1] as i32));
            let bottom = (i64::from(m.y) + i64::from(m.height))
                .min(i64::from(area[1] as i32) + i64::from(area[3]));
            if bottom > top {
                return Monitor {
                    y: top as i32,
                    height: (bottom - top) as u16,
                    ..m
                };
            }
        }
    }
    m
}

pub fn run(args: AppArgs) -> Result<(), String> {
    run_x11(args).map_err(|e| e.to_string())
}
fn run_x11(args: AppArgs) -> Result<(), Box<dyn std::error::Error>> {
    let (conn, screen_num) = x11rb::connect(None)?;
    let screen = &conn.setup().roots[screen_num];
    let shape_version = shape::query_version(&conn)?.reply()?;
    if (shape_version.major_version, shape_version.minor_version) < (1, 1) {
        return Err("XShape 1.1 is required for click-through input regions".into());
    }
    let displays = monitors(&conn, screen);
    let visual = screen
        .allowed_depths
        .iter()
        .filter(|d| d.depth == 32)
        .flat_map(|d| d.visuals.iter())
        .find(|v| {
            v.class == VisualClass::TRUE_COLOR
                && v.red_mask == 0xff0000
                && v.green_mask == 0xff00
                && v.blue_mask == 0xff
        });
    let (depth, visual_id) = visual
        .map(|v| (32, v.visual_id))
        .unwrap_or((screen.root_depth, screen.root_visual));
    let format = conn
        .setup()
        .pixmap_formats
        .iter()
        .find(|f| f.depth == depth)
        .ok_or("No X11 pixel format")?;
    if ![16, 24, 32].contains(&format.bits_per_pixel) {
        return Err("Unsupported X11 pixel format".into());
    }
    let native_visual = screen
        .allowed_depths
        .iter()
        .flat_map(|d| &d.visuals)
        .find(|v| v.visual_id == visual_id)
        .ok_or("No X11 visual")?;
    let colormap = conn.generate_id()?;
    conn.create_colormap(ColormapAlloc::NONE, colormap, screen.root, visual_id)?
        .check()?;
    let window = conn.generate_id()?;
    conn.create_window(
        depth,
        window,
        screen.root,
        0,
        0,
        360,
        240,
        0,
        WindowClass::INPUT_OUTPUT,
        visual_id,
        &CreateWindowAux::new()
            .background_pixel(0)
            .border_pixel(0)
            .colormap(colormap)
            .override_redirect(1)
            .event_mask(
                EventMask::EXPOSURE
                    | EventMask::BUTTON_PRESS
                    | EventMask::BUTTON_RELEASE
                    | EventMask::POINTER_MOTION
                    | EventMask::KEY_PRESS,
            ),
    )?
    .check()?;
    conn.change_property8(
        PropMode::REPLACE,
        window,
        AtomEnum::WM_NAME,
        AtomEnum::STRING,
        b"AI Usage Notch",
    )?;
    let gc = conn.generate_id()?;
    conn.create_gc(gc, window, &CreateGCAux::new())?.check()?;
    // Keycode lookup avoids assuming the conventional Xorg Escape keycode.
    let setup = conn.setup();
    let mapping = conn
        .get_keyboard_mapping(setup.min_keycode, setup.max_keycode - setup.min_keycode + 1)?
        .reply()?;
    let escape = mapping
        .keysyms
        .chunks(mapping.keysyms_per_keycode as usize)
        .position(|keys| keys.contains(&0xff1b))
        .map(|i| setup.min_keycode + i as u8);
    let enter = mapping
        .keysyms
        .chunks(mapping.keysyms_per_keycode as usize)
        .enumerate()
        .filter(|(_, keys)| keys.contains(&0xff0d) || keys.contains(&0xff8d))
        .map(|(i, _)| setup.min_keycode + i as u8)
        .collect::<Vec<_>>();
    let mut app = Desktop::new(args, displays.len());
    let mut drag: Option<(i16, f32)> = None;
    let m = work_area(&conn, screen.root, displays[app.monitor]);
    let mut frame = app.frame(
        1.0,
        super::resolve_dock_placement(
            app.top_offset,
            f32::from(m.height),
            crate::render::height(app.args.state.visible(&app.args.services).len()),
        )
        .notch_shift_y,
    );
    conn.map_window(window)?.check()?;
    if app.adjusting {
        conn.set_input_focus(InputFocus::POINTER_ROOT, window, x11rb::CURRENT_TIME)?;
    }
    while !app.quit {
        while let Some(event) = conn.poll_for_event()? {
            match event {
                Event::Expose(_) => app.dirty = true,
                Event::ButtonPress(e) => {
                    conn.set_input_focus(InputFocus::POINTER_ROOT, window, x11rb::CURRENT_TIME)?;
                    if e.detail == 1 {
                        if app.adjusting {
                            // X11 implicitly grabs the pointer until ButtonRelease, even outside the input shape.
                            drag = Some((e.root_y, app.top_offset));
                        } else if let Some(action) = hit(&frame, e.event_x as f32, e.event_y as f32)
                        {
                            app.action(action, displays.len());
                        }
                    } else if e.detail == 3 {
                        drag = None;
                        app.toggle_adjusting();
                    }
                }
                Event::MotionNotify(e) => {
                    if let Some((start_y, offset)) = drag {
                        let m = work_area(&conn, screen.root, displays[app.monitor]);
                        app.set_top_offset(
                            offset + (i32::from(e.root_y) - i32::from(start_y)) as f32,
                            f32::from(m.height),
                            frame.pixmap.height() as f32,
                        );
                    }
                }
                Event::ButtonRelease(e) if e.detail == 1 => {
                    if drag.take().is_some() {
                        app.save();
                    }
                }
                Event::KeyPress(e)
                    if app.adjusting && (Some(e.detail) == escape || enter.contains(&e.detail)) =>
                {
                    drag = None;
                    app.toggle_adjusting();
                    conn.ungrab_pointer(x11rb::CURRENT_TIME)?;
                }
                Event::KeyPress(e) if Some(e.detail) == escape => app.quit = true,
                Event::DestroyNotify(_) => app.quit = true,
                _ => {}
            }
        }
        let pointer = conn.query_pointer(window)?.reply()?;
        let x = pointer.win_x as f32;
        let y = pointer.win_y as f32;
        app.tick(if pointer.same_screen {
            hit(&frame, x, y)
        } else {
            None
        });
        if app.dirty {
            let m = work_area(&conn, screen.root, displays[app.monitor]);
            let win_h = crate::render::height(app.args.state.visible(&app.args.services).len());
            app.set_top_offset(app.top_offset, f32::from(m.height), win_h);
            let placement =
                super::resolve_dock_placement(app.top_offset, f32::from(m.height), win_h);
            frame = app.frame(1.0, placement.notch_shift_y);
            let width = frame.pixmap.width();
            let height = frame.pixmap.height();
            let x = m.x
                + if app.args.state.side == DockSide::Right {
                    i32::from(m.width) - width as i32
                } else {
                    0
                };
            let y = m.y + placement.window_top.round() as i32;
            conn.configure_window(
                window,
                &ConfigureWindowAux::new()
                    .x(x)
                    .y(y)
                    .width(width)
                    .height(height)
                    .stack_mode(StackMode::ABOVE),
            )?
            .check()?;
            let rects: Vec<_> = input_runs(&frame)
                .into_iter()
                .map(|(x, y, width)| Rectangle {
                    x,
                    y,
                    width,
                    height: 1,
                })
                .collect();
            shape::rectangles(
                &conn,
                shape::SO::SET,
                shape::SK::INPUT,
                ClipOrdering::UNSORTED,
                window,
                0,
                0,
                &rects,
            )?
            .check()?;
            // Without ARGB, also clip the visible surface so transparent pixels do not become a black rectangle.
            if depth != 32 {
                shape::rectangles(
                    &conn,
                    shape::SO::SET,
                    shape::SK::BOUNDING,
                    ClipOrdering::UNSORTED,
                    window,
                    0,
                    0,
                    &rects,
                )?
                .check()?;
            }
            let bpp = usize::from(format.bits_per_pixel / 8);
            let pad = usize::from(format.scanline_pad / 8);
            let stride = (width as usize * bpp).div_ceil(pad) * pad;
            let mut pixels = vec![0u8; stride * height as usize];
            let channel = |value: u8, mask: u32| -> u32 {
                if mask == 0 {
                    return 0;
                }
                let shift = mask.trailing_zeros();
                ((u32::from(value) * (mask >> shift) + 127) / 255) << shift
            };
            for (row, src) in pixels
                .chunks_exact_mut(stride)
                .zip(frame.pixmap.data().chunks_exact(width as usize * 4))
            {
                for (dst, rgba) in row
                    .chunks_exact_mut(bpp)
                    .take(width as usize)
                    .zip(src.chunks_exact(4))
                {
                    let mut value = channel(rgba[0], native_visual.red_mask)
                        | channel(rgba[1], native_visual.green_mask)
                        | channel(rgba[2], native_visual.blue_mask);
                    if depth == 32 {
                        value |= u32::from(rgba[3]) << 24;
                    }
                    let bytes = if conn.setup().image_byte_order == ImageOrder::LSB_FIRST {
                        value.to_le_bytes()
                    } else {
                        value.to_be_bytes()
                    };
                    if conn.setup().image_byte_order == ImageOrder::LSB_FIRST {
                        dst.copy_from_slice(&bytes[..bpp]);
                    } else {
                        dst.copy_from_slice(&bytes[4 - bpp..]);
                    }
                }
            }
            // Core PutImage must fit the server's request size (commonly 256 KiB).
            let rows = ((conn.maximum_request_bytes().saturating_sub(64)) / stride).max(1);
            for (i, chunk) in pixels.chunks(stride * rows).enumerate() {
                conn.put_image(
                    ImageFormat::Z_PIXMAP,
                    window,
                    gc,
                    width as u16,
                    (chunk.len() / stride) as u16,
                    0,
                    (i * rows) as i16,
                    0,
                    depth,
                    chunk,
                )?
                .check()?;
            }
            conn.flush()?;
            app.dirty = false;
        }
        thread::sleep(Duration::from_millis(16));
    }
    app.save();
    conn.destroy_window(window)?.check()?;
    conn.free_gc(gc)?;
    conn.free_colormap(colormap)?;
    conn.flush()?;
    Ok(())
}
