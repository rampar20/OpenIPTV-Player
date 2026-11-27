use eframe::egui::{self, Color32, Key, Stroke};

pub const RING: Color32 = Color32::from_rgb(170, 245, 245);

fn typing_id() -> egui::Id {
    egui::Id::new("openiptv-nav-typing")
}

/// Draw the keyboard and remote highlight, and keep it on screen.
pub fn ring(ui: &egui::Ui, response: &egui::Response) {
    ring_rounded(ui, response, 8.0);
}

/// The same around a pill or a circle, whose ends are half its height round.
pub fn pill_ring(ui: &egui::Ui, response: &egui::Response) {
    ring_rounded(ui, response, response.rect.height() / 2.0);
}

/// The same around a control with corners this round.
pub fn ring_with(ui: &egui::Ui, response: &egui::Response, radius: f32) {
    ring_rounded(ui, response, radius);
}

fn ring_rounded(ui: &egui::Ui, response: &egui::Response, radius: f32) {
    if response.has_focus() {
        response.scroll_to_me(Some(egui::Align::Center));
        ui.painter().rect_stroke(response.rect, radius, Stroke::new(2.5_f32, RING), egui::StrokeKind::Outside);
    }
}

/// If nothing is highlighted and the user presses a direction or select key,
/// start from this control.
/// Pointer click, or OK / Enter / Space while this control has the remote highlight.
pub fn activate(response: &egui::Response) -> bool {
    if response.clicked() {
        return true;
    }
    response.has_focus()
        && response.ctx.input(|input| {
            input.key_pressed(Key::Enter) || input.key_pressed(Key::Space)
        })
}

pub fn claim(response: &egui::Response) {
    if claimable(response) && !stay_pending(response.ctx.cumulative_pass_nr(), &response.ctx) {
        response.request_focus();
    }
}

/// The same, but the first key stops on this control instead of moving on from it. egui moves
/// focus at the end of the frame the key arrived in, so this takes focus in the next one.
pub fn claim_and_stay(response: &egui::Response) {
    let pass = response.ctx.cumulative_pass_nr();
    if claimable(response) && !stay_pending(pass, &response.ctx) {
        response.ctx.data_mut(|data| data.insert_temp(stay_id(), (pass, response.id)));
        response.ctx.request_repaint();
    } else if response.ctx.data(|data| data.get_temp::<(u64, egui::Id)>(stay_id())) == Some((pass.wrapping_sub(1), response.id)) {
        response.request_focus();
    }
}

fn stay_id() -> egui::Id {
    egui::Id::new("openiptv-nav-stay")
}

fn stay_pending(pass: u64, ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp::<(u64, egui::Id)>(stay_id())).is_some_and(|(asked, _)| asked == pass)
}

/// A direction or select key was pressed, nothing has focus, and this control is not behind an
/// open window. Such a page draws first, and no key could move focus off it again.
fn claimable(response: &egui::Response) -> bool {
    let steer = response.ctx.input(|input| {
        input.key_pressed(Key::ArrowUp)
            || input.key_pressed(Key::ArrowDown)
            || input.key_pressed(Key::ArrowLeft)
            || input.key_pressed(Key::ArrowRight)
            || input.key_pressed(Key::Enter)
            || input.key_pressed(Key::Space)
            || input.key_pressed(Key::Tab)
    });
    steer && response.ctx.memory(|memory| memory.focused().is_none() && memory.allows_interaction(response.layer_id))
}

pub fn note_typing(ui: &egui::Ui, response: &egui::Response) {
    if response.has_focus() {
        ui.ctx().data_mut(|data| data.insert_temp(typing_id(), true));
    }
}

/// True when a text field had the highlight on the previous frame.
pub fn take_typing(ctx: &egui::Context) -> bool {
    let typing = ctx.data(|data| data.get_temp::<bool>(typing_id()).unwrap_or(false));
    ctx.data_mut(|data| data.insert_temp(typing_id(), false));
    typing
}

pub fn back_pressed(ctx: &egui::Context) -> bool {
    ctx.input(|input| input.key_pressed(Key::Escape) || input.key_pressed(Key::BrowserBack))
}

pub fn leave_text(ctx: &egui::Context) {
    if let Some(id) = ctx.memory(|memory| memory.focused()) {
        ctx.memory_mut(|memory| memory.surrender_focus(id));
    }
}

/// True on the first frame a window with this title shows, for giving it the highlight once.
/// Closing a window forgets its title (see `settings_modal`), so it is true again next time.
pub fn first_frame(ctx: &egui::Context, title: &str) -> bool {
    let id = egui::Id::new("nav-modal-title");
    if ctx.data(|data| data.get_temp::<String>(id)).as_deref() == Some(title) {
        return false;
    }
    ctx.data_mut(|data| data.insert_temp(id, title.to_string()));
    true
}

/// The highlight as egui records it. `Response::has_focus` is also false while the window itself
/// is in the background, and these must agree with `hold_window_arrows`, which reads the record.
fn holds_focus(response: &egui::Response) -> bool {
    response.ctx.memory(|memory| memory.has_focus(response.id))
}

/// True on the first frame a window shows: it was not drawn on the frame before.
pub fn window_opens(ctx: &egui::Context, window: &str) -> bool {
    let key = egui::Id::new(("openiptv-window-shown", window));
    let pass = ctx.cumulative_pass_nr();
    let last = ctx.data(|data| data.get_temp::<u64>(key));
    ctx.data_mut(|data| data.insert_temp(key, pass));
    last.is_none_or(|last| last.saturating_add(1) < pass)
}

fn steer_id() -> egui::Id {
    egui::Id::new("openiptv-nav-window-steer")
}

fn steered_id() -> egui::Id {
    egui::Id::new("openiptv-nav-steered")
}

fn keeps_id() -> egui::Id {
    egui::Id::new("openiptv-nav-keeps")
}

/// While this control has the highlight, the arrow keys move it by `steer_in_window`'s choice
/// instead of egui's, which sends Right from Home's tall LiveTV tile to the bar beside its foot.
pub fn steered(response: &egui::Response) {
    if holds_focus(response) {
        response.ctx.data_mut(|data| data.insert_temp(steered_id(), response.id));
    }
}

/// True when a `steered` control with the highlight was sent this way, taking the move so the
/// page can send the highlight somewhere of its own choosing instead.
pub fn take_step(response: &egui::Response, step: egui::Vec2) -> bool {
    if !holds_focus(response) {
        return false;
    }
    let ctx = &response.ctx;
    if ctx.data(|data| data.get_temp::<egui::Vec2>(steer_id())) != Some(step) {
        return false;
    }
    ctx.data_mut(|data| data.remove::<egui::Vec2>(steer_id()));
    true
}

/// While this control has the highlight, it keeps the arrows it uses itself: a slider its own
/// direction, About's text Up and Down to scroll.
pub fn keep_arrows(response: &egui::Response, sideways: bool, upright: bool) {
    if holds_focus(response) {
        response.ctx.data_mut(|data| data.insert_temp(keeps_id(), (response.id, sideways, upright)));
    }
}

/// While a window is open over the page, egui still counts the controls behind it when an arrow
/// key moves the highlight, picks one, and then drops the highlight because the window blocks it.
/// So with something in the window highlighted, or a control that asked with `steered`, this takes
/// the arrow keys out before egui sees them, and `steer_in_window` moves the highlight instead.
/// Left and Right stay with a text field, which moves its cursor with them.
pub fn hold_window_arrows(ctx: &egui::Context, raw_input: &mut egui::RawInput) {
    // Each is asked for again on every frame the control draws with the highlight.
    let (steered, keeps) = ctx.data_mut(|data| {
        let taken = (data.get_temp::<egui::Id>(steered_id()), data.get_temp::<(egui::Id, bool, bool)>(keeps_id()));
        data.remove::<egui::Id>(steered_id());
        data.remove::<(egui::Id, bool, bool)>(keeps_id());
        taken
    });
    let Some(focused) = ctx.memory(|memory| memory.focused()) else {
        return;
    };
    let keeps = keeps.filter(|(id, _, _)| *id == focused);
    let window = ctx.memory(|memory| memory.top_modal_layer()).is_some()
        // Nothing in the window is highlighted yet, so its own claim takes the first key.
        && ctx.read_response(focused).is_some_and(|response| ctx.memory(|memory| memory.allows_interaction(response.layer_id)));
    if !window && steered != Some(focused) {
        return;
    }
    // Only a text field keeps a text state.
    let typing = egui::TextEdit::load_state(ctx, focused).is_some();
    let (keep_sideways, keep_upright) = keeps.map_or((typing, false), |(_, sideways, upright)| (sideways || typing, upright));
    let mut direction = None;
    raw_input.events.retain(|event| {
        let egui::Event::Key { key, pressed, .. } = event else {
            return true;
        };
        let step = match key {
            Key::ArrowUp if !keep_upright => egui::Vec2::UP,
            Key::ArrowDown if !keep_upright => egui::Vec2::DOWN,
            Key::ArrowLeft if !keep_sideways => egui::Vec2::LEFT,
            Key::ArrowRight if !keep_sideways => egui::Vec2::RIGHT,
            _ => return true,
        };
        if *pressed {
            direction = Some(step);
        }
        false
    });
    if let Some(step) = direction {
        ctx.data_mut(|data| data.insert_temp(steer_id(), step));
    }
}

/// Moves the highlight held back by `hold_window_arrows` to the nearest control in that
/// direction that can take clicks: the window's own and anything over it, or the whole page
/// when no window is open. A control counts if egui's 90 degree cone holds it, and the nearest is
/// the one with the smallest gap in that direction plus twice how far its middle is out of line.
pub fn steer_in_window(ctx: &egui::Context) {
    let Some(step) = ctx.data_mut(|data| data.remove_temp::<egui::Vec2>(steer_id())) else {
        return;
    };
    let Some(focused) = ctx.memory(|memory| memory.focused()) else {
        return;
    };
    // Read out first: asking about a layer inside `viewport` would take the context's lock twice.
    let drawn: Vec<(egui::LayerId, egui::Id, egui::Rect)> = ctx.viewport(|viewport| {
        viewport
            .this_pass
            .widgets
            .layers()
            .flat_map(|(_, widgets)| widgets.iter())
            .filter(|widget| widget.enabled && widget.sense.is_focusable())
            .map(|widget| (widget.layer_id, widget.id, widget.interact_rect))
            .collect()
    });
    let targets: Vec<(egui::Id, egui::Rect)> = drawn
        .into_iter()
        .filter(|(layer, _, _)| ctx.memory(|memory| memory.allows_interaction(*layer)))
        .map(|(_, id, rect)| (id, rect))
        .collect();
    let Some(from) = targets.iter().find(|(id, _)| *id == focused).map(|(_, rect)| *rect) else {
        return;
    };
    fn apart(a: egui::Rangef, b: egui::Rangef) -> f32 {
        if a.intersection(b).span() >= 0.5 * b.span().min(a.span()) {
            0.0
        } else {
            a.center() - b.center()
        }
    }
    let upright = step.x == 0.0;
    // The 90 degree cone first. Failing that, anything on that side: a window's controls are
    // often off to one side of its buttons, and nothing else could reach them.
    let nearest = |least: f32| {
        targets
        .iter()
        .filter(|(id, _)| *id != focused)
        .filter_map(|(id, rect)| {
            let to = egui::vec2(apart(rect.x_range(), from.x_range()), apart(rect.y_range(), from.y_range()));
            if to.normalized().dot(step) < least {
                return None;
            }
            let (gap, out_of_line) = if upright {
                let gap = if step.y > 0.0 { rect.top() - from.bottom() } else { from.top() - rect.bottom() };
                (gap, (rect.center().x - from.center().x).abs())
            } else {
                let gap = if step.x > 0.0 { rect.left() - from.right() } else { from.left() - rect.right() };
                (gap, (rect.center().y - from.center().y).abs())
            };
            Some((*id, gap.max(0.0) + 2.0 * out_of_line))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
    };
    if let Some((id, _)) = nearest(0.5_f32.sqrt()).or_else(|| nearest(0.05)) {
        ctx.memory_mut(|memory| memory.request_focus(id));
    }
}
