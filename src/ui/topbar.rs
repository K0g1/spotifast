//! Navigation arrows, search, and the account menu above every page.

use std::sync::Arc;

use egui::{Align, CornerRadius, Galley, Layout, Sense, UiBuilder, Vec2, pos2, vec2};

use crate::api::models::pick_image;
use crate::app::App;
use crate::i18n::gettext;
use crate::model::{Action, BackgroundActivity, Page};
use crate::theme::{self, Icon, Palette};

/// The gap the bar keeps between everything it lays out.
const ITEM_SPACING: f32 = 8.0;
/// The account avatar, and the icon in each of the three buttons beside it.
const AVATAR_SIZE: f32 = 36.0;
const ICON_BUTTON_ICON: f32 = 19.0;
/// `theme::icon_button` pads its icon by 12 px.
const ICON_BUTTON_SIZE: f32 = ICON_BUTTON_ICON + 12.0;
const SPINNER_SIZE: f32 = 15.0;
/// A badge is as tall as its text plus this, and as wide as its text plus
/// the icon and matching padding at both ends.
const BADGE_PADDING_Y: f32 = 12.0;
const BADGE_ICON_CENTER: f32 = 14.0;
const BADGE_TEXT_LEFT: f32 = 24.0;
/// The text starts 24 px in; leave 8 px after it to match the space before
/// the icon.
const BADGE_PADDING_X: f32 = BADGE_TEXT_LEFT + 8.0;
/// The width the search field aims for, the most it ever takes, and the
/// least it shrinks to before the badges give up their labels instead.
const SEARCH_IDEAL: f32 = 200.0;
const SEARCH_MAX: f32 = 440.0;
const SEARCH_FLOOR: f32 = 130.0;
// After the badges collapse, a right panel can leave less than 130 points.
// Keep the original 80-point minimum inside the page's own toolbar.
const SEARCH_MIN: f32 = 80.0;
/// Everything at the right end whose width never changes: the page padding,
/// the avatar, the gap the account menu leaves, the three icon buttons, and
/// the spacing between them. The cursor stops at the left edge of the last
/// button, so this counts three gaps, not four. The spinner and the badges
/// are measured on top of it because they come and go.
const RIGHT_CONTROLS_WIDTH: f32 =
    super::widgets::PAGE_PADDING + AVATAR_SIZE + 4.0 + 3.0 * ICON_BUTTON_SIZE + 3.0 * ITEM_SPACING;

/// What precedes the field until the bar has drawn once: the page padding,
/// the back and forward buttons and the gaps after them.
const NAV_BUTTON_SIZE: f32 = 32.0;
const NAV_HISTORY_WIDTH: f32 = 2.0 * (NAV_BUTTON_SIZE + ITEM_SPACING);
const COMPACT_SEARCH_MIN: f32 = 60.0;
const LEAD_GUESS: f32 = super::widgets::PAGE_PADDING + NAV_HISTORY_WIDTH + 8.0;
// With the library hidden, the bar also carries the library and Home buttons.
const LIBRARY_CONTROL_WIDTH: f32 = 2.0 * (NAV_BUTTON_SIZE + ITEM_SPACING) + 2.0;
const COMPACT_RIGHT_WIDTH: f32 = super::widgets::PAGE_PADDING + AVATAR_SIZE;
const FIELD_GAP: f32 = 4.0;
/// A badge collapsed to its icon: a square as tall as its 12.5 pt label.
const BADGE_CHIP: f32 = 15.0 + BADGE_PADDING_Y;

fn lead_id() -> egui::Id {
    egui::Id::unique("topbar-lead")
}

/// The narrowest the bar, and so the page under it, can be before its
/// controls run into each other: the narrowest field, with the spinner and
/// both badges as icons. Counting them even while they are away keeps the
/// panels and the window from changing width as they come and go.
pub fn least_width(ctx: &egui::Context) -> f32 {
    least_width_for_library(ctx, None)
}

fn measured_lead(ctx: &egui::Context) -> (f32, f32) {
    ctx.data(|data| data.get_temp(lead_id()))
        .unwrap_or((LEAD_GUESS, 1.0))
}

/// The normal one-row layout's minimum, using this frame's visible library
/// width. The window's own minimum may use the settled target instead.
pub(super) fn least_width_for_library(ctx: &egui::Context, fraction: Option<f32>) -> f32 {
    let (lead, measured_fraction) = measured_lead(ctx);
    least_width_after(lead + library_controls_width(fraction.unwrap_or(measured_fraction)))
}

fn library_controls_width(fraction: f32) -> f32 {
    LIBRARY_CONTROL_WIDTH * (1.0 - fraction)
}

/// The account menu's width inside its hairline edge.
const ACCOUNT_MENU_WIDTH: f32 = 200.0;

/// Where the account menu's left edge goes so that it ends at the avatar's
/// right edge: `avatar` with its left moved there, on a whole pixel.
/// Lined up by its end, the menu was placed from the width it measured on
/// the last frame, and at a zoom such as 90% that width depends on where
/// the menu sits on the pixel grid, so each repaint moved it a pixel and
/// back. From its start, its place no longer depends on its width.
fn account_menu_anchor(avatar: egui::Rect, pixels_per_point: f32) -> egui::Rect {
    // The hairline edge takes a point on each side.
    let left = avatar.right() - ACCOUNT_MENU_WIDTH - 2.0;
    let left = (left * pixels_per_point).round() / pixels_per_point;
    egui::Rect::from_min_max(egui::pos2(left, avatar.top()), avatar.max)
}

fn least_width_after(lead: f32) -> f32 {
    lead + SEARCH_MIN
        + RIGHT_CONTROLS_WIDTH
        + SPINNER_SIZE
        + ITEM_SPACING
        + 2.0 * (ITEM_SPACING + BADGE_CHIP)
}

/// Tuck away the redundant Settings icon first, then the low-frequency
/// view controls, and only finally the device/update/status chips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Trailing {
    All,
    NoSettings,
    StatusOnly,
    AccountOnly,
}

impl Trailing {
    fn actions_in_menu(self) -> bool {
        matches!(self, Self::StatusOnly | Self::AccountOnly)
    }
}

/// How the top bar divides itself for one window width.
#[derive(Clone, Copy, Debug, PartialEq)]
struct TopbarFit {
    search: f32,
    labels: bool,
    trailing: Trailing,
    second_row: bool,
}

/// Divide the bar. The search field keeps the half it has always had, but
/// never so much that the right end has to reach over it. The search width
/// stays continuous as secondary actions move into the account menu.
fn topbar_fit(room: f32, controls: f32, labelled: f32, icons: f32, visualizer: bool) -> TopbarFit {
    if room >= controls + icons + SEARCH_MIN {
        let ideal = (room * 0.5).clamp(SEARCH_IDEAL, SEARCH_MAX);
        let labels = room - controls - labelled >= SEARCH_FLOOR;
        let badges = if labels { labelled } else { icons };
        return TopbarFit {
            search: (room - controls - badges).clamp(SEARCH_MIN, ideal),
            labels,
            trailing: Trailing::All,
            second_row: false,
        };
    }
    let button = ICON_BUTTON_SIZE + ITEM_SPACING;
    let all_buttons = button * if visualizer { 3.0 } else { 2.0 };
    let trailing = if room >= controls - button + icons + SEARCH_MIN {
        Trailing::NoSettings
    } else if room >= controls - all_buttons + icons + SEARCH_MIN {
        Trailing::StatusOnly
    } else {
        Trailing::AccountOnly
    };
    let remaining = room - COMPACT_RIGHT_WIDTH - FIELD_GAP;
    let second_row = trailing == Trailing::AccountOnly && remaining < COMPACT_SEARCH_MIN;
    TopbarFit {
        search: if second_row {
            0.0
        } else {
            remaining.min(SEARCH_MIN)
        },
        labels: false,
        trailing,
        second_row,
    }
}

/// The controls at the right end that make way, one at a time in this order,
/// when a window held narrow by its monitor leaves less than `least_width`.
/// Most are within reach elsewhere: Settings in the account menu, MilkDrop on
/// its shortcut, the device in the player bar. Listening activity is not, so
/// it is the last of the buttons to go. The offline sign goes after
/// everything: without it the pages still say so.
const YIELDING: [Yielding; 7] = [
    Yielding::Settings,
    Yielding::Visualizer,
    Yielding::Friends,
    Yielding::Spinner,
    Yielding::Device,
    Yielding::Update,
    Yielding::Offline,
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Yielding {
    Settings,
    Visualizer,
    Friends,
    Spinner,
    Device,
    Update,
    Offline,
}

/// How many of the `YIELDING` controls to leave out so the rest fits beside
/// the narrowest search field. `needed` is the room everything asks for with
/// that field, and `widths` what each control gives back, 0 when it is away.
fn controls_to_drop(room: f32, mut needed: f32, widths: [f32; YIELDING.len()]) -> usize {
    if needed <= room {
        return 0;
    }
    // With this little room, keep the field and the first control apart.
    needed += ITEM_SPACING;
    let mut dropped = 0;
    while needed > room && dropped < widths.len() {
        needed -= widths[dropped];
        dropped += 1;
    }
    dropped
}

/// What a badge asks of the bar, including the spacing before it.
fn badge_width(galley: Option<&Arc<Galley>>, labels: bool) -> f32 {
    galley.map_or(0.0, |galley| {
        ITEM_SPACING
            + if labels {
                galley.size().x + BADGE_PADDING_X
            } else {
                galley.size().y + BADGE_PADDING_Y
            }
    })
}

/// A pill at the right end of the bar: an icon with its label, or the icon
/// alone once the bar is too narrow to spare the room for words.
fn badge(
    ui: &mut egui::Ui,
    palette: &Palette,
    icon: Icon,
    galley: Arc<Galley>,
    labels: bool,
) -> egui::Response {
    let height = galley.size().y + BADGE_PADDING_Y;
    let size = if labels {
        vec2(galley.size().x + BADGE_PADDING_X, height)
    } else {
        Vec2::splat(height)
    };
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    // Collapsed to its icon the badge has no text on screen, so its label
    // reaches a screen reader as the widget's name.
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), galley.text())
    });
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(14),
        palette.accent.gamma_multiply(0.16),
    );
    let icon_center = if labels {
        pos2(rect.left() + BADGE_ICON_CENTER, rect.center().y)
    } else {
        rect.center()
    };
    icon.image(palette.accent, 13.0).paint_at(
        ui,
        egui::Rect::from_center_size(icon_center, Vec2::splat(13.0)),
    );
    if labels {
        ui.painter().galley(
            pos2(
                rect.left() + BADGE_TEXT_LEFT,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            palette.accent,
        );
    }
    response
}

fn nav_button(
    ui: &mut egui::Ui,
    palette: &Palette,
    icon: Icon,
    enabled: bool,
    tooltip: &str,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        Vec2::splat(32.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tooltip));
    if ui.is_rect_visible(rect) {
        let fill = if palette.dark {
            egui::Color32::from_black_alpha(90)
        } else {
            egui::Color32::from_black_alpha(20)
        };
        let scale = if enabled {
            theme::disc_scale(ui, &response)
        } else {
            1.0
        };
        ui.painter()
            .circle_filled(rect.center(), 16.0 * scale, fill);
        let color = if !enabled {
            palette.dim
        } else if response.hovered() || response.has_focus() {
            palette.text
        } else {
            palette.secondary
        };
        theme::paint_icon(ui, icon, rect, 20.0, color);
    }
    theme::focus_ring(ui, &response);
    if enabled {
        response.on_hover_text(tooltip)
    } else {
        response
    }
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let locale = app.locale;
    let width = ui.available_width();
    let content_rect = ui.ctx().content_rect();
    // A short split viewport can be physically smaller than the app's
    // minimum at an enlarged zoom. Keep its second row in one place even
    // during a panel slide, instead of pushing page content down mid-slide.
    let stacked = content_rect.width() < crate::window::MAIN_MIN_SIZE[0];
    // During a slide the caption buttons can span the page and the
    // right panel. Leave room for the part still over the page.
    let mut footprint = fastframe_titlebar::footprint(ui.ctx(), theme::CUSTOM_TOP_BAR_HEIGHT);
    let beside = (content_rect.right() - ui.max_rect().right()).max(0.0);
    footprint.right = (footprint.right - beside).max(0.0);
    let mut window_controls = super::controls_reservation(footprint, false, false, width);
    let library_fraction = super::sidebar::visible_fraction(ui.ctx(), app.settings.sidebar_visible);
    let library_controls = library_controls_width(library_fraction);
    let padding = super::widgets::PAGE_PADDING.min(width / 8.0);
    if cfg!(target_os = "linux") && footprint.left > 0.0 {
        // Reserve vertically only as the moving edge approaches the native
        // controls, easing into it while the two still have room apart.
        let left = (ui.max_rect().left() - content_rect.left()).max(0.0) + padding;
        let inset = egui::remap_clamp(
            left,
            footprint.left..=footprint.left + 24.0,
            footprint.height..=0.0,
        );
        window_controls.topbar_top = window_controls.topbar_top.max(inset);
    }
    // Where the titlebar used to be: the bar grows upwards into that space and
    // its empty parts drag the window.
    let inset = theme::titlebar_inset(ui.ctx());
    let content_height = theme::top_bar_height() + inset;
    if fastframe_titlebar::enabled() {
        fastframe_titlebar::drag(
            ui,
            egui::Rect::from_min_size(
                ui.cursor().min,
                vec2(width, content_height + window_controls.topbar_top),
            ),
        );
    }
    // Balance the visible Windows header, including the gap below the
    // control row.
    let top_padding = if cfg!(windows) && fastframe_titlebar::enabled() {
        4.0
    } else {
        0.0
    };
    ui.add_space(window_controls.topbar_top + top_padding);
    // At very high zoom a tiled page can be narrower than three buttons.
    // Keep history available in the same menu that holds the other tools.
    let nav_in_menu = width - 2.0 * padding - window_controls.topbar_width - library_controls
        < NAV_HISTORY_WIDTH + AVATAR_SIZE + 8.0;
    let layout = ui.allocate_ui_with_layout(
        vec2(width, content_height - top_padding),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.add_space(padding);
            ui.spacing_mut().item_spacing.x = ITEM_SPACING;
            library_nav(app, ui, library_controls);
            if !nav_in_menu
                && nav_button(
                    ui,
                    &palette,
                    Icon::ChevronLeft,
                    app.can_go_back(),
                    &gettext(locale, "Back"),
                )
                .clicked()
            {
                app.actions.push(Action::Back);
            }
            if !nav_in_menu
                && nav_button(
                    ui,
                    &palette,
                    Icon::ChevronRight,
                    app.can_go_forward(),
                    &gettext(locale, "Forward"),
                )
                .clicked()
            {
                app.actions.push(Action::Forward);
            }
            if !nav_in_menu {
                ui.add_space(8.0);
            }

            // The badges sit at the right end but grow with their text, so
            // measure them here, before the search field takes its share.
            let remote_now = app
                .now_playing()
                .filter(|now| !now.local && !app.targets_own_soloist());
            let device_icon = remote_now
                .as_ref()
                .and_then(|now| now.device_kind.as_deref())
                .map_or(Icon::Speaker, crate::ui::devices::device_icon);
            let device_galley = remote_now.map(|now| {
                let label = match now.device_name {
                    Some(device) => {
                        // Translators: {device} is the name of the device playing the music.
                        gettext(locale, "Playing on {device}").replace("{device}", &device)
                    }
                    None => gettext(locale, "Playing on another device").into_owned(),
                };
                ui.painter()
                    .layout_no_wrap(label, theme::medium(12.5), palette.accent)
            });
            let update = app.update.clone();
            let update_galley = update.as_ref().map(|update| {
                let label = match &app.update_download {
                    crate::updates::DownloadState::Ready(_) => {
                        gettext(locale, "Update ready").into_owned()
                    }
                    crate::updates::DownloadState::Downloading { .. } => {
                        gettext(locale, "Downloading update…").into_owned()
                    }
                    _ => {
                        // Translators: {version} is a version number such as 1.2.0.
                        gettext(locale, "Update to {version}").replace("{version}", &update.version)
                    }
                };
                ui.painter()
                    .layout_no_wrap(label, theme::medium(12.5), palette.accent)
            });
            // Ask once, so the bar reserves room for exactly the spinner it
            // then draws.
            let activity = app.background_activity();
            let busy = activity.is_some();
            let device_width = |labels: bool| badge_width(device_galley.as_ref(), labels);
            let update_width = |labels: bool| badge_width(update_galley.as_ref(), labels);
            let offline_width = if app.network_reachable {
                0.0
            } else {
                ICON_BUTTON_SIZE + 4.0
            };
            let visualizer = app.visualizers_available();
            let controls = RIGHT_CONTROLS_WIDTH
                - if !visualizer {
                    ICON_BUTTON_SIZE + ITEM_SPACING
                } else {
                    0.0
                }
                + offline_width
                + if busy {
                    SPINNER_SIZE + ITEM_SPACING
                } else {
                    0.0
                };

            let search_room = (ui.available_width() - window_controls.topbar_width).max(0.0);
            // What sits before the field: the page padding, the navigation
            // buttons, and any window buttons. The panels beside the page
            // keep room for it (`least_width`).
            let lead = width - ui.available_width()
                + window_controls.topbar_width
                + super::widgets::PAGE_PADDING
                - padding
                + if nav_in_menu {
                    NAV_HISTORY_WIDTH + 8.0
                } else {
                    0.0
                };
            ui.ctx().data_mut(|data| {
                data.insert_temp(lead_id(), (lead - library_controls, library_fraction));
            });
            let planned_room = search_room + if stacked { SEARCH_MIN } else { 0.0 };
            let button = ICON_BUTTON_SIZE + ITEM_SPACING;
            let widths = YIELDING.map(|control| match control {
                Yielding::Settings | Yielding::Friends => button,
                Yielding::Visualizer if visualizer => button,
                Yielding::Spinner if busy => SPINNER_SIZE + ITEM_SPACING,
                Yielding::Visualizer | Yielding::Spinner => 0.0,
                Yielding::Device => device_width(false),
                Yielding::Update => update_width(false),
                Yielding::Offline => offline_width,
            });
            let icons = device_width(false) + update_width(false);
            let dropped = controls_to_drop(planned_room, controls + icons + SEARCH_MIN, widths);
            let shows = |control: Yielding| !YIELDING[..dropped].contains(&control);
            let mut fit = topbar_fit(
                planned_room,
                controls,
                device_width(true) + update_width(true),
                icons,
                visualizer,
            );
            if dropped > 0 {
                let freed: f32 = widths[..dropped].iter().sum();
                fit.search = (planned_room - ITEM_SPACING - (controls + icons - freed)).max(0.0);
                fit.labels = false;
            }
            if stacked {
                fit.search = 0.0;
                fit.second_row = true;
            }
            let overflow = fit.trailing != Trailing::All || nav_in_menu || dropped > 0;
            if !fit.second_row {
                search(app, ui, fit.search);
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(window_controls.topbar_width);
                ui.add_space(padding);
                // Account.
                let (name, avatar) = app
                    .user
                    .as_ref()
                    .map(|user| {
                        (
                            user.name().to_string(),
                            pick_image(&user.images, app.art_px(28.0)).map(str::to_string),
                        )
                    })
                    .unwrap_or_default();
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(AVATAR_SIZE), Sense::hover());
                let response =
                    ui.interact(rect, egui::Id::unique("topbar-account"), Sense::click());
                let account_label = if name.is_empty() {
                    gettext(locale, "Account")
                } else {
                    name.as_str().into()
                };
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &account_label)
                });
                if ui.is_rect_visible(rect) {
                    let fill = if response.hovered() || response.has_focus() {
                        palette.surface_hover
                    } else {
                        palette.surface
                    };
                    ui.painter().circle_filled(rect.center(), 18.0, fill);
                    let inner = egui::Rect::from_center_size(rect.center(), Vec2::splat(28.0));
                    match avatar.as_deref() {
                        Some(url) => super::widgets::paint_cover(
                            ui,
                            &palette,
                            Some(url),
                            inner,
                            14.0,
                            Icon::User,
                            Some(app.backend.art()),
                        ),
                        None => {
                            let initial = name
                                .chars()
                                .next()
                                .unwrap_or('?')
                                .to_uppercase()
                                .to_string();
                            ui.painter()
                                .circle_filled(inner.center(), 14.0, palette.accent);
                            ui.painter().text(
                                inner.center(),
                                egui::Align2::CENTER_CENTER,
                                initial,
                                theme::bold(13.0),
                                palette.on_accent,
                            );
                        }
                    }
                }
                if overflow {
                    // The overflow cue stays attached to the account button
                    // rather than occupying more space in a narrow header.
                    let center = rect.right_bottom() - vec2(5.0, 5.0);
                    let active = fit.trailing == Trailing::AccountOnly
                        && (update.is_some() || device_galley.is_some() || !app.network_reachable);
                    let (fill, foreground) = if active {
                        (palette.accent, palette.on_accent)
                    } else {
                        (palette.surface_hover, palette.text)
                    };
                    ui.painter().circle_filled(center, 7.0, palette.surface);
                    ui.painter().circle_filled(center, 6.0, fill);
                    theme::paint_icon(
                        ui,
                        Icon::Ellipsis,
                        egui::Rect::from_center_size(center, Vec2::splat(10.0)),
                        10.0,
                        foreground,
                    );
                }
                theme::focus_ring(ui, &response);
                let response = response.on_hover_text(account_label.as_ref());
                let anchor = account_menu_anchor(response.rect, ui.ctx().pixels_per_point());
                fastframe_ui::Menu::new()
                    .min_width(ACCOUNT_MENU_WIDTH)
                    .max_width(ACCOUNT_MENU_WIDTH)
                    .placement(fastframe_ui::PopoverPlacement::BottomStart)
                    .show_beside(&response, anchor, |menu| {
                        let ui = menu.ui();
                        ui.add_space(4.0);
                        // The plan sits right under the name, as one block:
                        // a row of its own each would put a control's height
                        // between them (#1038).
                        ui.horizontal(|ui| {
                            ui.add_space(10.0);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                theme::text(ui, &name, theme::semibold(14.0), palette.text);
                                if let Some(product) =
                                    app.user.as_ref().and_then(|user| user.product.clone())
                                {
                                    theme::text(
                                        ui,
                                        capitalize(&product),
                                        theme::regular(12.0),
                                        palette.secondary,
                                    );
                                }
                            });
                        });
                        let ui = menu;
                        super::widgets::menu_separator(ui, &palette);
                        if super::widgets::menu_item(
                            ui,
                            &palette,
                            Some(Icon::Settings),
                            &gettext(locale, "Settings"),
                        ) {
                            app.actions.push(Action::Open(Page::Settings));
                        }
                        if fit.trailing.actions_in_menu() || nav_in_menu {
                            compact_actions(app, ui, fit.trailing.actions_in_menu(), nav_in_menu);
                        }
                        if fit.trailing == Trailing::AccountOnly {
                            compact_status(
                                app,
                                ui,
                                device_icon,
                                device_galley.as_ref().map(|galley| galley.text()),
                                update_galley.as_ref().map(|galley| galley.text()),
                                activity,
                            );
                        }
                        if super::widgets::menu_item(
                            ui,
                            &palette,
                            Some(Icon::Info),
                            &gettext(locale, "Keyboard shortcuts"),
                        ) {
                            app.actions
                                .push(Action::ShowDialog(crate::model::Dialog::Shortcuts));
                        }
                        super::widgets::menu_separator(ui, &palette);
                        if super::widgets::menu_item(
                            ui,
                            &palette,
                            Some(Icon::LogOut),
                            &gettext(locale, "Sign out"),
                        ) {
                            app.actions.push(Action::SignOut);
                        }
                    });
                if fit.trailing == Trailing::AccountOnly {
                    return;
                }
                if !app.network_reachable && shows(Yielding::Offline) {
                    ui.add_space(4.0);
                    let (rect, response) =
                        ui.allocate_exact_size(Vec2::splat(ICON_BUTTON_SIZE), Sense::hover());
                    if ui.is_rect_visible(rect) {
                        let fill = if response.hovered() {
                            if palette.dark {
                                egui::Color32::from_rgb(38, 110, 205)
                            } else {
                                egui::Color32::from_rgb(66, 133, 244)
                            }
                        } else if palette.dark {
                            egui::Color32::from_rgb(28, 92, 178)
                        } else {
                            egui::Color32::from_rgb(41, 121, 255)
                        };
                        ui.painter().circle_filled(rect.center(), 14.5, fill);
                        theme::paint_icon(
                            ui,
                            Icon::WifiOff,
                            rect,
                            ICON_BUTTON_ICON,
                            egui::Color32::WHITE,
                        );
                    }
                    response.on_hover_text(gettext(
                        locale,
                        "Spotifast is offline. Reconnecting automatically when connection returns.",
                    ));
                }
                ui.add_space(4.0);
                if fit.trailing == Trailing::All
                    && shows(Yielding::Settings)
                    && theme::icon_button(
                        ui,
                        Icon::Settings,
                        ICON_BUTTON_ICON,
                        palette.secondary,
                        palette.text,
                        &gettext(locale, "Settings"),
                    )
                    .clicked()
                {
                    app.actions.push(Action::Open(Page::Settings));
                }
                if !fit.trailing.actions_in_menu()
                    && visualizer
                    && shows(Yielding::Visualizer)
                    && theme::icon_button(
                        ui,
                        Icon::AudioLines,
                        ICON_BUTTON_ICON,
                        if app.settings.milkdrop_open {
                            palette.accent
                        } else {
                            palette.secondary
                        },
                        palette.text,
                        super::keys::platform_shortcut(
                            &gettext(locale, "MilkDrop visualiser (Ctrl+Shift+K)"),
                            &gettext(locale, "MilkDrop visualiser (Cmd+Shift+K)"),
                        ),
                    )
                    .clicked()
                {
                    app.actions.push(Action::ToggleWinampMilkdrop);
                }
                if !fit.trailing.actions_in_menu()
                    && shows(Yielding::Friends)
                    && theme::icon_button(
                        ui,
                        Icon::Users,
                        ICON_BUTTON_ICON,
                        if app.show_friends_panel {
                            palette.accent
                        } else {
                            palette.secondary
                        },
                        palette.text,
                        &gettext(locale, "Listening activity"),
                    )
                    .clicked()
                {
                    app.actions.push(Action::ToggleFriendsPanel);
                }
                // A quiet spinner once the app has been at something in the
                // background for a while, long enough that fast requests
                // never flash it.
                if let Some(activity) = activity.filter(|_| shows(Yielding::Spinner)) {
                    let hint = match activity {
                        BackgroundActivity::Library => gettext(locale, "Updating your library…"),
                        BackgroundActivity::Updates => gettext(locale, "Checking for updates…"),
                        BackgroundActivity::Spotify => gettext(locale, "Waiting for Spotify…"),
                    };
                    theme::spinner(ui, SPINNER_SIZE, palette.secondary)
                        .on_hover_text(hint.as_ref());
                }
                // Where playback is.
                if let Some(galley) = device_galley.filter(|_| shows(Yielding::Device)) {
                    let device = galley.text().to_owned();
                    let response = badge(ui, &palette, device_icon, galley, fit.labels);
                    // Without its label the badge still has to say where
                    // playback went.
                    let response = if fit.labels {
                        response
                    } else {
                        response.on_hover_text(device)
                    };
                    if response.clicked() {
                        app.actions.push(Action::ToggleDevicesPopup);
                    }
                }
                // A newer release. Most people never visit a releases page,
                // so the app says so, quietly, until they do.
                if let (Some(galley), Some(update)) = (update_galley, update)
                    && shows(Yielding::Update)
                    && badge(ui, &palette, Icon::Info, galley, fit.labels)
                        .on_hover_text(
                            // Translators: {version} is a version number such as 1.2.0.
                            gettext(locale, "Version {version} is available.")
                                .replace("{version}", &update.version),
                        )
                        .clicked()
                {
                    app.actions.push(Action::ShowUpdate);
                }
            });
            fit
        },
    );
    if layout.inner.second_row {
        let padding = super::widgets::PAGE_PADDING.min(width * 0.1);
        ui.allocate_ui_with_layout(vec2(width, 38.0), Layout::left_to_right(Align::Min), |ui| {
            ui.add_space(padding);
            search(app, ui, (width - 2.0 * padding).max(1.0));
        });
    }
}

fn search(app: &mut App, ui: &mut egui::Ui, search_width: f32) {
    let palette = app.palette;
    let locale = app.locale;
    let id = egui::Id::unique("global-search");
    let before = app.search.query.clone();
    if app.search.focus_requested {
        app.search.focus_requested = false;
        // As in browsers, select the query on focus so typing replaces
        // it. Apply the selection before the field draws: egui handles
        // typed text inside `TextEdit::show`, so a character arriving
        // this frame must already see the selection.
        let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        let end = app.search.query.chars().count();
        if end > 0 {
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    egui::text::CCursor::new(end),
                )));
            state.store(ui.ctx(), id);
        }
        ui.memory_mut(|memory| memory.request_focus(id));
    }
    let selected = egui::TextEdit::load_state(ui.ctx(), id)
        .and_then(|state| state.cursor.char_range())
        .is_some_and(|range| !range.is_empty());
    let response = super::widgets::search_field(
        ui,
        &palette,
        app.locale,
        id,
        &mut app.search.query,
        &gettext(locale, "What do you want to play?"),
        search_width,
    );
    // Clear empties the field and hands it focus in the same frame.
    // Neither should leave the page: only typing a query does.
    let cleared = app.search.query.is_empty() && !before.is_empty();
    if response.gained_focus() && !cleared && !matches!(app.page(), Page::Search) {
        app.actions.push(Action::Open(Page::Search));
    }
    if app.search.query != before {
        // Typing over a selection, or emptying the field, starts a
        // new query rather than editing the last one.
        if selected || app.search.query.is_empty() {
            app.actions.push(Action::EndSearchRun);
        }
        app.search.typed_at = Some(std::time::Instant::now());
        if !cleared && !matches!(app.page(), Page::Search) {
            app.actions.push(Action::Open(Page::Search));
        }
    }
    if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
        let query = app.search.query.clone();
        app.actions.push(Action::Search(query));
    }
    if response.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Escape)) {
        response.surrender_focus();
    }
}

fn library_nav(app: &mut App, ui: &mut egui::Ui, width: f32) {
    let origin = ui.cursor().min;
    ui.add_space(width);
    if width <= 0.0 {
        ui.skip_ahead_auto_ids(1);
        return;
    }
    let layout = Layout::left_to_right(Align::Center);
    let rect =
        egui::Rect::from_min_size(origin, vec2(LIBRARY_CONTROL_WIDTH, ui.available_height()));
    let mut nav = ui.new_child(
        UiBuilder::new()
            .id_salt("topbar-library")
            .max_rect(rect)
            .layout(layout),
    );
    nav.set_clip_rect(nav.clip_rect().intersect(egui::Rect::from_min_size(
        origin,
        vec2(width, rect.height()),
    )));
    nav.multiply_opacity(width / LIBRARY_CONTROL_WIDTH);
    let palette = app.palette;
    let locale = app.locale;
    if nav_button(
        &mut nav,
        &palette,
        Icon::PanelLeft,
        width >= NAV_BUTTON_SIZE && !app.settings.sidebar_visible,
        super::keys::platform_shortcut(
            &gettext(locale, "Show sidebar (Ctrl+B)"),
            &gettext(locale, "Show sidebar (Cmd+B)"),
        ),
    )
    .clicked()
    {
        app.actions.push(Action::ToggleSidebar);
    }
    nav.add_space(2.0);
    if nav_button(
        &mut nav,
        &palette,
        Icon::House,
        width >= LIBRARY_CONTROL_WIDTH - ITEM_SPACING,
        &gettext(locale, "Home"),
    )
    .clicked()
    {
        app.actions.push(Action::Open(Page::Home));
    }
}

fn compact_actions(app: &mut App, menu: &mut fastframe_ui::MenuUi<'_>, views: bool, history: bool) {
    let locale = app.locale;
    let palette = app.palette;
    if history {
        for (icon, name, enabled, action) in [
            (Icon::ChevronLeft, "Back", app.can_go_back(), Action::Back),
            (
                Icon::ChevronRight,
                "Forward",
                app.can_go_forward(),
                Action::Forward,
            ),
        ] {
            if super::widgets::menu_item_enabled(
                menu,
                &palette,
                Some(icon),
                &gettext(locale, name),
                enabled,
            ) {
                app.actions.push(action);
            }
        }
    }
    if views {
        for (icon, label, action) in [
            (
                Icon::Users,
                gettext(locale, "Listening activity").into_owned(),
                Action::ToggleFriendsPanel,
            ),
            (
                Icon::AudioLines,
                super::keys::platform_shortcut(
                    &gettext(locale, "MilkDrop visualiser (Ctrl+Shift+K)"),
                    &gettext(locale, "MilkDrop visualiser (Cmd+Shift+K)"),
                )
                .to_string(),
                Action::ToggleWinampMilkdrop,
            ),
        ] {
            if (icon != Icon::AudioLines || app.visualizers_available())
                && super::widgets::menu_item(menu, &palette, Some(icon), &label)
            {
                app.actions.push(action);
            }
        }
    }
    super::widgets::menu_separator(menu, &palette);
}

fn compact_status(
    app: &mut App,
    menu: &mut fastframe_ui::MenuUi<'_>,
    device_icon: Icon,
    device: Option<&str>,
    update: Option<&str>,
    activity: Option<BackgroundActivity>,
) {
    let locale = app.locale;
    let palette = app.palette;
    for (icon, label, action) in [
        (device_icon, device, Action::ToggleDevicesPopup),
        (Icon::Info, update, Action::ShowUpdate),
    ] {
        if let Some(label) = label
            && super::widgets::menu_item(menu, &palette, Some(icon), label)
        {
            app.actions.push(action);
        }
    }
    if !app.network_reachable {
        super::widgets::menu_item_enabled(
            menu,
            &palette,
            Some(Icon::WifiOff),
            &gettext(
                locale,
                "Spotifast is offline. Reconnecting automatically when connection returns.",
            ),
            false,
        );
    }
    if let Some(activity) = activity {
        let label = match activity {
            BackgroundActivity::Library => gettext(locale, "Updating your library…"),
            BackgroundActivity::Updates => gettext(locale, "Checking for updates…"),
            BackgroundActivity::Spotify => gettext(locale, "Waiting for Spotify…"),
        };
        // The same feedback is available in a compact window without an
        // extra permanently repainting spinner.
        super::widgets::menu_item_enabled(menu, &palette, None, &label, false);
    }
    super::widgets::menu_separator(menu, &palette);
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

#[cfg(test)]
mod topbar_fit_tests {
    use super::*;

    fn topbar_fit(room: f32, controls: f32, labelled: f32, icons: f32) -> TopbarFit {
        super::topbar_fit(room, controls, labelled, icons, true)
    }

    // What the badges measure on a bar showing "Playing on MacBook de Luis"
    // and "Update to 0.7.1", each including the spacing before it.
    const DEVICE: f32 = ITEM_SPACING + 180.0;
    const UPDATE: f32 = ITEM_SPACING + 152.0;
    // Collapsed, a badge is a square chip as tall as its text.
    const CHIP: f32 = ITEM_SPACING + 15.0 + BADGE_PADDING_Y;

    /// The narrowest bar the app can produce: a 760 px window, its sidebar,
    /// and the navigation buttons all taken out.
    const NARROWEST_BAR: f32 = 398.0;

    fn right_end(room: f32, labelled: f32, icons: f32) -> f32 {
        let fit = topbar_fit(room, RIGHT_CONTROLS_WIDTH, labelled, icons);
        let badges = if fit.labels { labelled } else { icons };
        RIGHT_CONTROLS_WIDTH + badges - (room - fit.search)
    }

    #[test]
    fn a_wide_bar_keeps_the_field_it_always_had() {
        let fit = topbar_fit(2000.0, RIGHT_CONTROLS_WIDTH, DEVICE + UPDATE, CHIP * 2.0);
        assert_eq!(fit.search, SEARCH_MAX);
        assert!(fit.labels);
        // Half the room, as before, while half still fits.
        let fit = topbar_fit(700.0, RIGHT_CONTROLS_WIDTH, 0.0, 0.0);
        assert_eq!(fit.search, 350.0);
    }

    #[test]
    fn the_right_end_never_reaches_over_the_search_field() {
        let mut room = NARROWEST_BAR;
        while room <= 2400.0 {
            for (labelled, icons) in [
                (0.0, 0.0),
                (DEVICE, CHIP),
                (UPDATE, CHIP),
                (DEVICE + UPDATE, CHIP * 2.0),
            ] {
                let over = right_end(room, labelled, icons);
                assert!(
                    over <= 0.0,
                    "badges overlap the field by {over} px on a {room} px bar"
                );
            }
            room += 1.0;
        }
    }

    #[test]
    fn a_right_panel_can_narrow_search_after_the_badges_collapse() {
        let room = RIGHT_CONTROLS_WIDTH + CHIP * 2.0 + 100.0;
        let fit = topbar_fit(room, RIGHT_CONTROLS_WIDTH, DEVICE + UPDATE, CHIP * 2.0);
        assert!(!fit.labels);
        assert_eq!(fit.search, 100.0);
        assert_eq!(right_end(room, DEVICE + UPDATE, CHIP * 2.0), 0.0);
    }

    #[test]
    fn a_narrow_bar_trades_the_badge_labels_for_their_icons() {
        assert!(topbar_fit(1400.0, RIGHT_CONTROLS_WIDTH, DEVICE, CHIP).labels);
        // The 1080 px window of the report that started this.
        assert!(topbar_fit(952.0, RIGHT_CONTROLS_WIDTH, DEVICE + UPDATE, CHIP * 2.0).labels);
        assert!(!topbar_fit(NARROWEST_BAR, RIGHT_CONTROLS_WIDTH, DEVICE, CHIP).labels);
    }

    /// At the least width the panels leave it, the bar still holds the
    /// spinner and both badges beside the narrowest field (#624).
    #[test]
    fn the_least_width_holds_every_control_beside_the_field() {
        let lead = LEAD_GUESS;
        let room = least_width_after(lead) - lead;
        let controls = RIGHT_CONTROLS_WIDTH + SPINNER_SIZE + ITEM_SPACING;
        let fit = topbar_fit(room, controls, DEVICE + UPDATE, CHIP * 2.0);
        assert!(!fit.labels);
        assert_eq!(fit.search, SEARCH_MIN);
        assert!(controls + CHIP * 2.0 + fit.search <= room);
    }

    /// Below the least width, controls make way one at a time, only as many
    /// as it takes, and never while everything fits.
    #[test]
    fn a_bar_below_its_least_width_leaves_out_what_does_not_fit() {
        let button = ICON_BUTTON_SIZE + ITEM_SPACING;
        let spinner = SPINNER_SIZE + ITEM_SPACING;
        let widths = [button, button, button, spinner, CHIP, CHIP, 0.0];
        let all: f32 = widths.iter().sum();
        let needed = least_width_after(0.0);
        assert_eq!(controls_to_drop(needed, needed, widths), 0);
        assert_eq!(controls_to_drop(needed - 1.0, needed, widths), 1);
        assert_eq!(controls_to_drop(needed - 40.0, needed, widths), 2);
        // A control that is away gives nothing back.
        let no_visualizer = [button, 0.0, button, spinner, CHIP, CHIP, 0.0];
        assert_eq!(controls_to_drop(needed - 40.0, needed, no_visualizer), 3);
        // The offline sign stays while leaving out the rest is enough.
        assert_eq!(
            controls_to_drop(needed - all + ITEM_SPACING, needed, widths),
            6
        );
        assert_eq!(controls_to_drop(needed - all, needed, widths), 7);
        assert_eq!(controls_to_drop(0.0, needed, widths), 7);
    }

    #[test]
    fn compact_layout_keeps_hit_targets_separate_at_every_width() {
        let controls = RIGHT_CONTROLS_WIDTH + ICON_BUTTON_SIZE + 4.0 + SPINNER_SIZE + ITEM_SPACING;
        for room in 60..=1800 {
            let room = f32::from(room as u16);
            let fit = topbar_fit(room, controls, DEVICE + UPDATE, CHIP * 2.0);
            let button = ICON_BUTTON_SIZE + ITEM_SPACING;
            let right = match fit.trailing {
                Trailing::All => {
                    controls
                        + if fit.labels {
                            DEVICE + UPDATE
                        } else {
                            CHIP * 2.0
                        }
                }
                Trailing::NoSettings => controls - button + CHIP * 2.0,
                Trailing::StatusOnly => controls - 3.0 * button + CHIP * 2.0,
                Trailing::AccountOnly => COMPACT_RIGHT_WIDTH,
            };
            assert!(fit.search + right <= room, "{fit:?}, {room}, {right}");
            if fit.second_row {
                assert_eq!(fit.trailing, Trailing::AccountOnly);
                assert_eq!(fit.search, 0.0);
            } else {
                assert!(fit.search >= COMPACT_SEARCH_MIN);
            }
        }
        let threshold = controls + CHIP * 2.0 + SEARCH_MIN;
        assert_eq!(
            topbar_fit(threshold - 0.5, controls, DEVICE + UPDATE, CHIP * 2.0).search,
            topbar_fit(threshold, controls, DEVICE + UPDATE, CHIP * 2.0).search,
            "Moving secondary actions to the account menu never jumps Search",
        );
    }

    #[cfg(feature = "demo")]
    #[test]
    fn collection_split_layout_keeps_search_and_account_available() {
        let directory =
            std::env::temp_dir().join(format!("motion-compact-topbar-{}", std::process::id()));
        let mut app = App::new(
            &crate::backend::Waker::default(),
            crate::paths::AppDirs {
                config: directory.join("config"),
                state: directory.join("state"),
                cache: directory.join("cache"),
            },
            crate::settings::Settings::default(),
            crate::app::AppOptions {
                media_controls: false,
                tray: false,
                restore_sign_in: false,
                autostart: false,
            },
        );
        let ctx = egui::Context::default();
        let mut step = 0;
        let mut draw = |app: &mut App, width, events| {
            step += 1;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 650.0),
                    )),
                    time: Some(f64::from(step) / 60.0),
                    events,
                    ..Default::default()
                },
                |ui| app.frame_ui(ui),
            );
            out.textures_delta.clear();
        };
        app.attach(&ctx);
        crate::demo::populate(&mut app);
        crate::demo::apply_flags(&mut app, Some("playlist:pl1"), Some("friends,update,dark"));
        app.settings.sidebar_width = 400.0;
        app.settings.queue_width = 450.0;
        app.network_reachable = false;
        for reduced in [false, true] {
            app.motion.set(reduced);
            crate::motion::apply(&ctx, reduced);
            for width in [
                760.,
                840.,
                900.,
                960.,
                1200.,
                960. / 1.25,
                900. / 1.25,
                900. / 1.5,
            ] {
                for _ in 0..3 {
                    draw(&mut app, width, vec![]);
                }
                let search = ctx
                    .read_response(egui::Id::unique("global-search"))
                    .expect("search exists");
                let account = ctx
                    .read_response(egui::Id::unique("topbar-account"))
                    .expect("account exists");
                let sidebar = egui::containers::panel::PanelState::load(
                    &ctx,
                    crate::ui::root_panel_id("sidebar"),
                )
                .unwrap()
                .outer_rect;
                let drawer = egui::containers::panel::PanelState::load(
                    &ctx,
                    crate::ui::root_panel_id("friends-panel"),
                )
                .unwrap()
                .outer_rect;
                assert!(
                    search.interact_rect.width() >= 11.0,
                    "{width} (reduced: {reduced}): usable search rect {:?}",
                    search.interact_rect
                );
                assert!(
                    account.interact_rect.width() >= 30.0,
                    "{width}: {:?}",
                    account.interact_rect
                );
                assert!(
                    !search.interact_rect.intersects(account.interact_rect),
                    "{width}: search and account overlap: {:?} vs {:?}",
                    search.interact_rect,
                    account.interact_rect
                );
                for rect in [search.interact_rect, account.interact_rect] {
                    assert!(
                        rect.left() >= sidebar.right() - 1.0,
                        "{width}: sidebar overlaps {rect:?}"
                    );
                    assert!(
                        rect.right() <= drawer.left() + 1.0,
                        "{width}: drawer overlaps {rect:?}"
                    );
                }
            }
        }
        let search = egui::Id::unique("global-search");
        app.search.focus_requested = true;
        draw(&mut app, 1200.0, vec![]);
        assert!(ctx.memory(|memory| memory.has_focus(search)));
        draw(&mut app, 720.0, vec![egui::Event::Text("Stone".into())]);
        assert!(ctx.memory(|memory| memory.has_focus(search)));
        assert_eq!(app.search.query, "Stone");
    }

    #[test]
    fn the_field_stays_readable_however_tight_the_bar_gets() {
        let mut room = NARROWEST_BAR;
        while room <= 2400.0 {
            let fit = topbar_fit(room, RIGHT_CONTROLS_WIDTH, DEVICE + UPDATE, CHIP * 2.0);
            assert!(fit.search >= SEARCH_FLOOR, "field is {} px", fit.search);
            assert!(fit.search <= SEARCH_MAX);
            room += 1.0;
        }
    }

    #[test]
    fn badge_leaves_matching_end_padding() {
        let ctx = egui::Context::default();
        let palette = Palette::dark();
        let mut rect = egui::Rect::NOTHING;
        let mut text_width = 0.0;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let galley = ui.painter().layout_no_wrap(
                "Playing on ZenbookS16".into(),
                theme::medium(12.5),
                palette.accent,
            );
            text_width = galley.size().x;
            assert_eq!(
                badge_width(Some(&galley), true),
                ITEM_SPACING + text_width + BADGE_PADDING_X
            );
            rect = badge(ui, &palette, Icon::Laptop, galley, true).rect;
        });
        output.textures_delta.clear();
        let right_padding = rect.width() - (BADGE_TEXT_LEFT + text_width);
        let left_icon_box_padding = BADGE_ICON_CENTER - 13.0 / 2.0;
        assert_eq!(right_padding, 8.0);
        assert!((right_padding - left_icon_box_padding).abs() <= 0.5);
    }
}
