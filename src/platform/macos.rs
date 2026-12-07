use super::{
    AppArgs,
    desktop::{Desktop, hit},
};
use crate::{
    model::DockSide,
    render::{Action, Frame, WIDTH, height},
};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::{Retained, autoreleasepool},
    sel,
};
use objc2_app_kit::*;
use objc2_foundation::{
    NSData, NSDate, NSDefaultRunLoopMode, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize,
    NSString,
};
use std::cell::{Cell, RefCell};

#[derive(Default)]
struct ViewData {
    image: RefCell<Option<Retained<NSImage>>>,
}
define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ViewData]
    struct NotchView;
    impl NotchView {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            if let Some(image) = self.ivars().image.borrow().as_ref() {
                image.drawInRect_fromRect_operation_fraction(self.bounds(),
                    NSRect::new(NSPoint::new(0.0, 0.0), image.size()), NSCompositingOperation::Copy, 1.0);
            }
        }
    }
);
define_class!(
    #[unsafe(super(NSWindow))]
    #[thread_kind = MainThreadOnly]
    struct NotchWindow;
    impl NotchWindow {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> bool { true }
    }
);
define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Cell<isize>]
    struct MenuTarget;
    unsafe impl NSObjectProtocol for MenuTarget {}
    impl MenuTarget {
        #[unsafe(method(choose:))]
        fn choose(&self, sender: &NSMenuItem) { self.ivars().set(sender.tag()); }
    }
);

#[derive(Clone, Copy)]
struct Monitor {
    frame: NSRect,
    work: NSRect,
    scale: f32,
}
fn monitors(mtm: MainThreadMarker) -> Vec<Monitor> {
    let mut result: Vec<_> = NSScreen::screens(mtm)
        .iter()
        .map(|s| Monitor {
            frame: s.frame(),
            work: s.visibleFrame(),
            scale: s.backingScaleFactor() as f32,
        })
        .collect();
    result.sort_by(|a, b| {
        a.frame
            .origin
            .x
            .total_cmp(&b.frame.origin.x)
            .then_with(|| b.frame.origin.y.total_cmp(&a.frame.origin.y))
    });
    result
}
fn placement(m: Monitor, side: DockSide, h: f64) -> NSRect {
    // AppKit global coordinates grow upward; tiny-skia and hit boxes grow downward.
    let x = m.frame.origin.x
        + if side == DockSide::Right {
            m.frame.size.width - f64::from(WIDTH)
        } else {
            0.0
        };
    NSRect::new(
        NSPoint::new(x, m.work.origin.y + (m.work.size.height - h) / 2.0),
        NSSize::new(f64::from(WIDTH), h),
    )
}
fn cursor(frame: &Frame, rect: NSRect, scale: f32) -> (Option<Action>, bool) {
    cursor_at(NSEvent::mouseLocation(), frame, rect, scale)
}
fn cursor_at(p: NSPoint, frame: &Frame, rect: NSRect, scale: f32) -> (Option<Action>, bool) {
    let x = (p.x - rect.origin.x) as f32;
    let y = (rect.origin.y + rect.size.height - p.y) as f32;
    let px = (x * scale).floor() as i32;
    let py = (y * scale).floor() as i32;
    let visible = px >= 0
        && py >= 0
        && frame
            .pixmap
            .pixel(px as u32, py as u32)
            .is_some_and(|p| p.alpha() != 0);
    (if visible { hit(frame, x, y) } else { None }, visible)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn appkit_coordinates_and_retina_input() {
        let m = Monitor {
            frame: NSRect::new(NSPoint::new(-1920.0, -1080.0), NSSize::new(1920.0, 1080.0)),
            work: NSRect::new(NSPoint::new(-1920.0, -1050.0), NSSize::new(1920.0, 1020.0)),
            scale: 2.0,
        };
        let rect = placement(m, DockSide::Right, 208.0);
        assert_eq!(rect.origin.x, -360.0);
        assert_eq!(rect.origin.y, -644.0);
        assert_eq!(placement(m, DockSide::Left, 208.0).origin.x, -1920.0);
        let mut pixmap = tiny_skia::Pixmap::new(720, 416).unwrap();
        pixmap.data_mut()[(20 * 720 + 40) * 4 + 3] = 255;
        let frame = Frame {
            pixmap,
            hits: vec![crate::render::HitBox {
                x: 20.0,
                y: 10.0,
                w: 1.0,
                h: 1.0,
                action: Action::Ring(0),
            }],
        };
        let point = NSPoint::new(
            rect.origin.x + 20.0,
            rect.origin.y + rect.size.height - 10.0,
        );
        assert_eq!(
            cursor_at(point, &frame, rect, 2.0),
            (Some(Action::Ring(0)), true)
        );
        assert_eq!(
            cursor_at(
                NSPoint::new(rect.origin.x - 1.0, point.y),
                &frame,
                rect,
                2.0
            ),
            (None, false)
        );
        assert_eq!(
            cursor_at(NSPoint::new(point.x + 1.0, point.y), &frame, rect, 2.0),
            (None, false)
        );
    }
}
fn menu(mtm: MainThreadMarker, view: &NotchView, event: &NSEvent) -> Option<Action> {
    let allocated = MenuTarget::alloc(mtm).set_ivars(Cell::new(0));
    let target: Retained<MenuTarget> = unsafe { msg_send![super(allocated), init] };
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    for (index, label) in ["Refresh", "Switch Side", "Switch Monitor", "Quit"]
        .iter()
        .enumerate()
    {
        let item = unsafe {
            menu.addItemWithTitle_action_keyEquivalent(
                &NSString::from_str(label),
                Some(sel!(choose:)),
                &NSString::from_str(""),
            )
        };
        item.setTag(index as isize + 1);
        unsafe {
            item.setTarget(Some(&target));
        }
    }
    NSMenu::popUpContextMenu_withEvent_forView(&menu, event, view);
    match target.ivars().get() {
        1 => Some(Action::Refresh),
        2 => Some(Action::Side),
        3 => Some(Action::Monitor),
        4 => Some(Action::Quit),
        _ => None,
    }
}
pub fn run(args: AppArgs) -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("AppKit must run on the main thread")?;
    autoreleasepool(|_| {
        let application = NSApplication::sharedApplication(mtm);
        application.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        let displays = monitors(mtm);
        if displays.is_empty() {
            return Err("No display monitors found".into());
        }
        let mut app = Desktop::new(args, displays.len());
        let mut scale = displays[app.monitor].scale;
        let h = f64::from(height(app.args.state.visible(&app.args.services).len()));
        let mut rect = placement(displays[app.monitor], app.args.state.side, h);
        let allocated = NotchWindow::alloc(mtm).set_ivars(());
        let window: Retained<NotchWindow> = unsafe {
            msg_send![super(allocated), initWithContentRect: rect,
                styleMask: NSWindowStyleMask::Borderless, backing: NSBackingStoreType::Buffered, defer: false]
        };
        // Retained owns the window; closing it must not perform an extra release.
        unsafe {
            window.setReleasedWhenClosed(false);
        }
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        window.setHasShadow(false);
        window.setLevel(NSFloatingWindowLevel);
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::Stationary,
        );
        let allocated = NotchView::alloc(mtm).set_ivars(ViewData::default());
        let view: Retained<NotchView> = unsafe {
            msg_send![super(allocated), initWithFrame: NSRect::new(NSPoint::new(0.0,0.0), rect.size)]
        };
        window.setContentView(Some(&view));
        window.orderFrontRegardless();
        application.finishLaunching();
        let mut frame = app.frame(scale);
        while !app.quit {
            let result: Result<(), String> = autoreleasepool(|_| {
                let (hover, visible) = cursor(&frame, rect, scale);
                window.setIgnoresMouseEvents(!visible);
                app.tick(hover);
                if app.dirty {
                    scale = displays[app.monitor].scale;
                    let h = f64::from(height(app.args.state.visible(&app.args.services).len()));
                    rect = placement(displays[app.monitor], app.args.state.side, h);
                    frame = app.frame(scale);
                    let png = frame.pixmap.encode_png().map_err(|e| e.to_string())?;
                    let data = NSData::with_bytes(&png);
                    let image = NSImage::initWithData(NSImage::alloc(), &data)
                        .ok_or("Could not decode rendered image")?;
                    image.setSize(rect.size);
                    *view.ivars().image.borrow_mut() = Some(image);
                    window.setFrame_display(rect, false);
                    view.setNeedsDisplay(true);
                    window.displayIfNeeded();
                    app.dirty = false;
                }
                let deadline = NSDate::dateWithTimeIntervalSinceNow(0.016);
                if let Some(event) = application.nextEventMatchingMask_untilDate_inMode_dequeue(
                    NSEventMask::Any,
                    Some(&deadline),
                    unsafe { NSDefaultRunLoopMode },
                    true,
                ) {
                    let ours = event.windowNumber() == window.windowNumber();
                    match event.r#type() {
                        NSEventType::LeftMouseDown if ours => {
                            window.makeKeyWindow();
                            let p = event.locationInWindow();
                            if let Some(action) =
                                hit(&frame, p.x as f32, (rect.size.height - p.y) as f32)
                            {
                                app.action(action, displays.len());
                            }
                        }
                        NSEventType::RightMouseDown if ours => {
                            if let Some(action) = menu(mtm, &view, &event) {
                                app.action(action, displays.len());
                            }
                        }
                        NSEventType::KeyDown if event.keyCode() == 53 => app.quit = true,
                        _ => application.sendEvent(&event),
                    }
                }
                application.updateWindows();
                Ok(())
            });
            if let Err(error) = result {
                window.close();
                return Err(error);
            }
        }
        app.save();
        window.close();
        Ok(())
    })
}
