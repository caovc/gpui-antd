//! Native Ant Design slider appearance around GPUI Kit base slider parts.
//!
//! Do not use `gpui_kit::component::slider::Slider`: its single `.bg()` paints
//! both the filled bar and a translucent thumb halo. Instead this wrapper
//! composes base `Slider` + `SliderTrack` + `SliderIndicator` + `SliderThumb`
//! against the same `Entity<SliderState>` gallery and callers already hold
//! (component re-exports that base state type).
//!
//! Painted parts:
//! - rail 4px, full radius, `surface_secondary` (disabled → `disabled_bg`)
//! - fill `theme.primary` (disabled → `theme.border`)
//! - thumb white + 2px primary border, ~14px circle
//!
//! Base Slider has no `reverse` API; reverse is applied only to fill geometry
//! for single-value sliders. Marks are painted from caller value/label pairs.
//! A drag-value tooltip is omitted (no base hook). Keyboard handling and
//! SliderEvent::Change stay. A range slider gives each thumb its own tab stop;
//! arrow keys move the focused thumb and stop at the other thumb, matching
//! pointer drag.

use crate::design_tokens::AntComponent;
use crate::{AntTheme, color};
use gpui_kit::base::slider::{SliderEvent, SliderState, SliderValue};
use gpui_kit::base::{
    AxisExt as _, Slider as BaseSlider, SliderIndicator, SliderThumb, SliderTrack,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Axis, Entity, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, RenderOnce, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px, relative,
};

/// Move one end of a range without crossing the other thumb.
///
/// `move_end` selects the upper thumb. Its floor is the lower thumb, and the
/// lower thumb's ceiling is the upper thumb.
pub fn slider_range_key(
    start: f32,
    end: f32,
    move_end: bool,
    min: f32,
    max: f32,
    step: f32,
    key: &str,
) -> Option<(f32, f32)> {
    if !start.is_finite() || !end.is_finite() || end < start {
        return None;
    }
    let (floor, ceiling, current) = if move_end {
        (start, max, end)
    } else {
        (min, end, start)
    };
    let next = slider_key_value(current, floor, ceiling, step, key)?;
    if move_end {
        Some((start, next))
    } else {
        Some((next, end))
    }
}

/// Clamp a keyboard increment to an integer or decimal SliderState step.
/// Reject invalid intervals instead of propagating NaN into layout or value.
pub fn slider_key_value(current: f32, min: f32, max: f32, step: f32, key: &str) -> Option<f32> {
    if !current.is_finite()
        || !min.is_finite()
        || !max.is_finite()
        || !step.is_finite()
        || step <= 0.
        || max <= min
    {
        return None;
    }
    let value = match key {
        "left" | "down" => current - step,
        "right" | "up" => current + step,
        "pageup" => current + step * 10.,
        "pagedown" => current - step * 10.,
        "home" => min,
        "end" => max,
        _ => return None,
    }
    .clamp(min, max);
    let steps = ((value - min) / step).round();
    let snapped = (min + steps * step).clamp(min, max);
    Some(if matches!(key, "end") {
        max
    } else if matches!(key, "home") {
        min
    } else {
        (snapped * 10000.).round() / 10000.
    })
}

/// Ant Design rail / fill / thumb-border colors for the current disabled state.
///
/// Returns `(rail, fill, thumb_border)`.
pub fn slider_ant_colors(
    theme: AntTheme,
    disabled: bool,
) -> (gpui_kit::Hsla, gpui_kit::Hsla, gpui_kit::Hsla) {
    let token = theme.component(AntComponent::Slider);
    let fill = if disabled {
        theme.border
    } else {
        token.color_primary.unwrap_or(theme.primary)
    };
    let rail = if disabled {
        theme.disabled_bg
    } else {
        token.color_bg.unwrap_or(theme.surface_secondary)
    };
    let thumb_border = if disabled {
        theme.disabled_text
    } else {
        token.color_border.unwrap_or(fill)
    };
    (rail, fill, thumb_border)
}

/// Position of a mark along the track, as a 0..=1 ratio of `min..=max`.
///
/// Values outside the range clamp to the ends. Invalid ranges return `None`.
pub fn slider_mark_ratio(value: f32, min: f32, max: f32) -> Option<f32> {
    if !value.is_finite() || !min.is_finite() || !max.is_finite() || max <= min {
        return None;
    }
    Some(((value - min) / (max - min)).clamp(0., 1.))
}

#[derive(IntoElement)]
pub struct AntSlider {
    state: Entity<SliderState>,
    theme: AntTheme,
    disabled: bool,
    vertical: bool,
    /// When true, single-value fill runs from the thumb toward max (base has no reverse API).
    reverse: bool,
    show_value: bool,
    height: f32,
    marks: Vec<(f32, SharedString)>,
}
impl AntSlider {
    pub fn new(state: &Entity<SliderState>) -> Self {
        Self {
            state: state.clone(),
            theme: AntTheme::default(),
            disabled: false,
            vertical: false,
            reverse: false,
            show_value: false,
            height: 180.,
            marks: Vec::new(),
        }
    }
    pub fn theme(mut self, t: AntTheme) -> Self {
        self.theme = t;
        self
    }
    pub fn disabled(mut self, v: bool) -> Self {
        self.disabled = v;
        self
    }
    pub fn vertical(mut self, v: bool) -> Self {
        self.vertical = v;
        self
    }
    /// Reverse the filled side for single-value sliders (fill geometry only).
    pub fn reverse(mut self, v: bool) -> Self {
        self.reverse = v;
        self
    }
    pub fn show_value(mut self, v: bool) -> Self {
        self.show_value = v;
        self
    }
    pub fn height(mut self, v: f32) -> Self {
        self.height = v.max(60.);
        self
    }
    /// Label drawn at `value` on the track. Out-of-range values sit on the nearer end.
    pub fn mark(mut self, value: f32, label: impl Into<SharedString>) -> Self {
        self.marks.push((value, label.into()));
        self
    }
}
impl RenderOnce for AntSlider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = self.theme;
        let vertical = self.vertical;
        let disabled = self.disabled;
        let reverse = self.reverse;
        let height = self.height;
        let show_value = self.show_value;
        let marks = self.marks;
        let state = self.state;
        let value = state.read(cx).value();
        let percentage = state.read(cx).percentage();
        let is_range = value.is_range();
        let min = state.read(cx).min_value();
        let max = state.read(cx).max_value();
        let (rail_color, fill_color, thumb_border) = slider_ant_colors(t, disabled);
        let thumb_fill = color(0xffffff);
        let axis = if vertical {
            Axis::Vertical
        } else {
            Axis::Horizontal
        };
        // Base has no reverse flag; invert fill ends for single-value only.
        let (bar_start, bar_end) = if reverse && !is_range {
            (relative(percentage.end), relative(0.))
        } else {
            (relative(percentage.start), relative(1. - percentage.end))
        };
        let id = format!("ant-slider-{:?}", state.entity_id());
        let focus: FocusHandle = window
            .use_keyed_state(id.clone(), cx, {
                let tab = !is_range;
                move |_, cx| cx.focus_handle().tab_stop(tab)
            })
            .read(cx)
            .clone();
        let start_focus: FocusHandle = window
            .use_keyed_state(format!("{id}-start"), cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let end_focus: FocusHandle = window
            .use_keyed_state(format!("{id}-end"), cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let key_state = state.clone();
        let key_focus = focus.clone();
        let handle_key = move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
            if disabled
                || !key_focus.is_focused(window)
                || event.keystroke.modifiers.modified()
                || event.keystroke.is_ime_in_progress()
            {
                return;
            }
            let current = key_state.read(cx).value();
            let SliderValue::Single(current) = current else {
                return;
            };
            let next = {
                let model = key_state.read(cx);
                slider_key_value(
                    current,
                    model.min_value(),
                    model.max_value(),
                    model.step_value(),
                    event.keystroke.key.as_str(),
                )
            };
            if let Some(next) = next {
                if (next - current).abs() > f32::EPSILON {
                    key_state.update(cx, |model, cx| {
                        model.set_value(next, window, cx);
                        cx.emit(SliderEvent::Change(SliderValue::Single(next)));
                    });
                }
                window.prevent_default();
                cx.stop_propagation();
            }
        };

        // 14px circular thumb centered on the 4px rail ((14-4)/2 = 5).
        let range_start = value.start();
        let range_end = value.end();
        let step = state.read(cx).step_value();
        let thumb =
            |position: gpui_kit::DefiniteLength, start: bool, focus: Option<FocusHandle>| {
                let thumb_value = if start { range_start } else { range_end };
                let thumb_min = if start { min } else { range_start };
                let thumb_max = if start { range_end } else { max };
                SliderThumb::new(&state)
                    .axis(axis)
                    .start(start)
                    .disabled(disabled)
                    .absolute()
                    .when(axis.is_horizontal(), |this| {
                        this.top(px(-5.)).left(position).ml(px(-7.))
                    })
                    .when(axis.is_vertical(), |this| {
                        this.bottom(position).left(px(-5.)).mb(px(-7.))
                    })
                    .flex_shrink_0()
                    .size(px(14.))
                    .rounded_full()
                    .bg(thumb_fill)
                    .border_2()
                    .border_color(thumb_border)
                    .when(!disabled, |this| this.cursor_pointer())
                    .when_some(focus, |this, focus| {
                        let key_state = state.clone();
                        let key_focus = focus.clone();
                        this.role(Role::Slider)
                            .track_focus(&focus)
                            .aria_numeric_value(f64::from(thumb_value))
                            .aria_min_numeric_value(f64::from(thumb_min))
                            .aria_max_numeric_value(f64::from(thumb_max))
                            .aria_numeric_value_step(f64::from(step))
                            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                                if disabled
                                    || !key_focus.is_focused(window)
                                    || event.keystroke.modifiers.modified()
                                    || event.keystroke.is_ime_in_progress()
                                {
                                    return;
                                }
                                let SliderValue::Range(current_start, current_end) =
                                    key_state.read(cx).value()
                                else {
                                    return;
                                };
                                let next = {
                                    let model = key_state.read(cx);
                                    slider_range_key(
                                        current_start,
                                        current_end,
                                        !start,
                                        model.min_value(),
                                        model.max_value(),
                                        model.step_value(),
                                        event.keystroke.key.as_str(),
                                    )
                                };
                                if let Some((next_start, next_end)) = next {
                                    if (next_start - current_start).abs() > f32::EPSILON
                                        || (next_end - current_end).abs() > f32::EPSILON
                                    {
                                        let next_value = SliderValue::Range(next_start, next_end);
                                        key_state.update(cx, |model, cx| {
                                            model.set_value(next_value, window, cx);
                                            cx.emit(SliderEvent::Change(next_value));
                                        });
                                    }
                                    window.prevent_default();
                                    cx.stop_propagation();
                                }
                            })
                    })
            };

        let slider = BaseSlider::new(&state)
            .axis(axis)
            .disabled(disabled)
            .flex()
            .items_center()
            .justify_center()
            .when(vertical, |this| this.h(px(height)).w(px(22.)))
            .when(!vertical, |this| this.w_full().h(px(26.)))
            .child(
                SliderTrack::new(&state)
                    .axis(axis)
                    .disabled(disabled)
                    .flex()
                    .when(axis.is_horizontal(), |this| {
                        this.items_center().h(px(26.)).w_full()
                    })
                    .when(axis.is_vertical(), |this| {
                        this.justify_center().w(px(22.)).h_full()
                    })
                    .flex_shrink_0()
                    .child(
                        SliderIndicator::new(&state)
                            .relative()
                            .when(axis.is_horizontal(), |this| this.w_full().h(px(4.)))
                            .when(axis.is_vertical(), |this| this.h_full().w(px(4.)))
                            .bg(rail_color)
                            .rounded_full()
                            .child(
                                div()
                                    .absolute()
                                    .when(axis.is_horizontal(), |this| {
                                        this.h_full().left(bar_start).right(bar_end)
                                    })
                                    .when(axis.is_vertical(), |this| {
                                        this.w_full().bottom(bar_start).top(bar_end)
                                    })
                                    .bg(fill_color)
                                    .rounded_full(),
                            )
                            .when(is_range, |this| {
                                this.child(thumb(
                                    relative(percentage.start),
                                    true,
                                    Some(start_focus.clone()),
                                ))
                            })
                            .child(thumb(
                                relative(percentage.end),
                                false,
                                is_range.then(|| end_focus.clone()),
                            )),
                    ),
            );

        let mark_color = if disabled {
            t.disabled_text
        } else {
            t.text_secondary
        };
        let mark_row = (!marks.is_empty()).then(|| {
            div()
                .relative()
                .when(!vertical, |this| this.w_full().h(px(18.)).mt(px(2.)))
                .when(vertical, |this| this.h(px(height)).w(px(36.)))
                .children(marks.into_iter().filter_map(|(mark_value, label)| {
                    let mut ratio = slider_mark_ratio(mark_value, min, max)?;
                    if reverse && !is_range {
                        ratio = 1. - ratio;
                    }
                    Some(
                        div()
                            .absolute()
                            .when(!vertical, |this| {
                                this.left(relative(ratio))
                                    .top_0()
                                    .w(px(48.))
                                    .ml(px(-24.))
                                    .text_center()
                            })
                            .when(vertical, |this| {
                                this.bottom(relative(ratio)).left_0().mb(px(-8.))
                            })
                            .text_size(px(12.))
                            .text_color(mark_color)
                            .child(label),
                    )
                }))
        });

        div()
            .id(id)
            .when(!is_range, |this| {
                this.role(Role::Slider).track_focus(&focus)
            })
            .when(is_range, |this| this.role(Role::Group))
            .on_key_down(handle_key)
            .when(!disabled, |this| this.cursor_pointer())
            .when(vertical, |this| this.flex().items_center().gap(px(12.)))
            .when(!vertical, |this| {
                this.flex().items_center().gap(px(14.)).w_full()
            })
            .child(
                div()
                    .when(!vertical, |this| this.flex().flex_col().flex_1().w_full())
                    .when(vertical, |this| this.flex().items_center().gap(px(8.)))
                    .child(slider)
                    .children(mark_row),
            )
            .when(show_value, |this| {
                this.child(
                    div()
                        .text_size(px(13.))
                        .text_color(if disabled {
                            t.disabled_text
                        } else {
                            t.text_secondary
                        })
                        .child(value.to_string()),
                )
            })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slider_keyboard_clamps_and_quantizes() {
        assert_eq!(slider_key_value(0., 0., 100., 5., "left"), Some(0.));
        assert_eq!(slider_key_value(50., 0., 100., 5., "right"), Some(55.));
        assert_eq!(slider_key_value(50., 0., 100., 5., "pageup"), Some(100.));
        assert_eq!(slider_key_value(49., 0., 100., 5., "home"), Some(0.));
        assert_eq!(slider_key_value(49., 0., 100., 5., "end"), Some(100.));
        assert_eq!(slider_key_value(0.2, 0., 1., 0.1, "right"), Some(0.3));
    }
    #[test]
    fn slider_keyboard_rejects_invalid_inputs() {
        assert_eq!(slider_key_value(5., 0., 10., 0., "up"), None);
        assert_eq!(slider_key_value(f32::NAN, 0., 10., 1., "up"), None);
        assert_eq!(slider_key_value(5., 10., 0., 1., "up"), None);
        assert_eq!(slider_key_value(5., 0., 10., 1., "space"), None);
    }
    #[test]
    fn range_keyboard_moves_one_thumb_and_stops_at_the_other() {
        assert_eq!(
            slider_range_key(20., 80., false, 0., 100., 5., "right"),
            Some((25., 80.))
        );
        assert_eq!(
            slider_range_key(20., 80., true, 0., 100., 5., "left"),
            Some((20., 75.))
        );
        assert_eq!(
            slider_range_key(20., 80., false, 0., 100., 5., "end"),
            Some((80., 80.))
        );
        assert_eq!(
            slider_range_key(20., 80., true, 0., 100., 5., "home"),
            Some((20., 20.))
        );
        assert_eq!(
            slider_range_key(20., 80., true, 0., 100., 5., "end"),
            Some((20., 100.))
        );
        assert_eq!(
            slider_range_key(20., 80., false, 0., 100., 5., "pageup"),
            Some((70., 80.))
        );
        assert_eq!(
            slider_range_key(80., 20., false, 0., 100., 5., "right"),
            None
        );
        assert_eq!(
            slider_range_key(20., 80., false, 0., 100., 5., "space"),
            None
        );
    }
    #[test]
    fn slider_marks_clamp_to_the_track() {
        assert_eq!(slider_mark_ratio(25., 0., 100.), Some(0.25));
        assert_eq!(slider_mark_ratio(-10., 0., 100.), Some(0.));
        assert_eq!(slider_mark_ratio(140., 0., 100.), Some(1.));
        assert_eq!(slider_mark_ratio(1., 10., 0.), None);
        assert_eq!(slider_mark_ratio(f32::NAN, 0., 10.), None);
    }
    #[test]
    fn slider_ant_colors_follow_disabled_state() {
        let t = AntTheme::light();
        let (rail, fill, border) = slider_ant_colors(t, false);
        assert_eq!(rail, t.surface_secondary);
        assert_eq!(fill, t.primary);
        assert_eq!(border, t.primary);
        let (rail_d, fill_d, border_d) = slider_ant_colors(t, true);
        assert_eq!(rail_d, t.disabled_bg);
        assert_eq!(fill_d, t.border);
        assert_eq!(border_d, t.disabled_text);
    }
}
