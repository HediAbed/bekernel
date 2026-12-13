use std::rc::Rc;

use host_browser::{abi, on};
use host_core::{DisplayMode, FrameShape, SizeRequest};

use crate::config::{DPI, PICTURE_SAMPLE_STRIDE, RESIZE_SETTLE_MS, RGBA_BYTES};
use crate::page::Page;

const MIN_SIDE: f64 = 1.0;
const RED_AT: usize = 0;
const GREEN_AT: usize = 1;
const BLUE_AT: usize = 2;
const NO_TOKEN: u32 = 0;

fn has_picture(rgba: &[u8]) -> bool {
    rgba.as_chunks::<RGBA_BYTES>()
        .0
        .iter()
        .step_by(PICTURE_SAMPLE_STRIDE)
        .any(|pixel| pixel[RED_AT] != 0 || pixel[GREEN_AT] != 0 || pixel[BLUE_AT] != 0)
}

impl Page {
    pub fn install_screen(self: &Rc<Self>) {
        let mut tags = self.tags.get();
        let paint = Rc::downgrade(self);
        tags.frame = on(move |_| {
            if let Some(page) = paint.upgrade() {
                page.paint();
            }
        });
        let settle = Rc::downgrade(self);
        tags.resize = on(move |_| {
            if let Some(page) = settle.upgrade() {
                page.offer_size();
            }
        });
        self.tags.set(tags);
        let observer = abi::observe_resize(self.canvas, on_resize(self));
        self.screen.borrow_mut().observer = Some(observer);
    }

    pub fn screen_size(&self) -> SizeRequest {
        let side = |pixels: f64| pixels.floor().max(MIN_SIDE);
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let whole = |pixels: f64| side(pixels) as u32;
        SizeRequest {
            width: whole(abi::client_width(self.canvas)),
            height: whole(abi::client_height(self.canvas)),
            dpi: Some(DPI),
        }
    }

    pub fn attach_screen(self: &Rc<Self>) {
        let frame = abi::request_frame(self.tags.get().frame);
        {
            let mut screen = self.screen.borrow_mut();
            screen.attached = true;
            screen.frame = Some(frame);
        }
        self.offer_size_when_settled();
    }

    pub fn detach_screen(&self) {
        let mut screen = self.screen.borrow_mut();
        screen.attached = false;
        if let Some(frame) = screen.frame.take() {
            abi::cancel_frame(frame);
        }
        if let Some(timer) = screen.resize_timer.take() {
            abi::clear_timer(timer);
        }
        if let Some(observer) = screen.observer.take() {
            abi::release_resize_observer(observer);
        }
    }

    pub fn set_mode(&self, mode: Option<DisplayMode>) {
        let mut screen = self.screen.borrow_mut();
        screen.shown = None;
        screen.picture_shown = false;
        screen.mode = mode;
        let Some(mode) = mode else {
            screen.image = Vec::new();
            return;
        };
        abi::resize_canvas(self.canvas, mode.width, mode.height);
        let bytes = (mode.width as usize) * (mode.height as usize) * RGBA_BYTES;
        screen.image = vec![0; bytes];
    }

    fn paint(self: &Rc<Self>) {
        if !self.screen.borrow().attached {
            return;
        }
        if let Some(session) = self.session() {
            self.paint_from(&session);
        }
        let frame = abi::request_frame(self.tags.get().frame);
        self.screen.borrow_mut().frame = Some(frame);
    }

    fn paint_from(&self, session: &crate::session::Session) {
        session.acquire_frame();
        let shape = session.frame_shape();
        let shown = self.screen.borrow().shown;
        let fresh =
            shape.filter(|shape| !self.screen.borrow().image.is_empty() && Some(shape.sequence) != shown);
        session.request_frame();
        if let Some(shape) = fresh {
            self.show(session, shape);
        }
    }

    fn show(&self, session: &crate::session::Session, shape: FrameShape) {
        let mut screen = self.screen.borrow_mut();
        let Some(mode) = screen.mode else { return };
        if shape.width != mode.width
            || shape.height != mode.height
            || !session.read_frame(shape, &mut screen.image)
        {
            return;
        }
        abi::put_pixels(self.context, &screen.image, shape.width, shape.height);
        screen.shown = Some(shape.sequence);
        if !screen.picture_shown && has_picture(&screen.image) {
            screen.picture_shown = true;
            drop(screen);
            self.status.hide();
        }
    }

    pub fn offer_size_when_settled(&self) {
        let mut screen = self.screen.borrow_mut();
        if let Some(timer) = screen.resize_timer.take() {
            abi::clear_timer(timer);
        }
        if screen.attached {
            screen.resize_timer = Some(abi::start_timer(RESIZE_SETTLE_MS, self.tags.get().resize, NO_TOKEN));
        }
    }

    fn offer_size(&self) {
        self.screen.borrow_mut().resize_timer = None;
        if let Some(session) = self.session() {
            session.update_display_size(self.screen_size());
        }
    }
}

fn on_resize(page: &Rc<Page>) -> u32 {
    let weak = Rc::downgrade(page);
    on(move |_| {
        if let Some(page) = weak.upgrade() {
            page.offer_size_when_settled();
        }
    })
}
