//! The left panel: navigation and Your Library.

mod projection;
use self::projection::{Row, order_entries, projected_rows};

use egui::{Align, CornerRadius, Frame, Id, Layout, Rect, Sense, UiBuilder, Vec2, pos2, vec2};

use crate::api::models::pick_image;
use crate::app::App;
use crate::i18n::{Locale, gettext};
use crate::model::{
    Action, AlbumAddTarget, Dialog, DragAlbum, DragEntry, DragTrack, Loadable, Page,
};
use crate::settings::{LIKED_SONGS_KEY, LibraryShelf as Filter, LibrarySort};
use crate::theme::{self, Icon, Palette};

const DEFAULT_ROW_HEIGHT: f32 = 60.0;
const COMPACT_ROW_HEIGHT: f32 = 32.0;

struct Entry {
    image: Option<String>,
    grid_image: Option<String>,
    name: String,
    subtitle: String,
    grid_subtitle: String,
    page: Page,
    uri: String,
    round: bool,
    liked: bool,
    /// The account's own playlist: the one it may rename and delete.
    owned: bool,
    /// A playlist the account may drop songs on.
    editable: bool,
    playlist_index: Option<usize>,
    /// A folder row: its rootlist id, whether it is rolled up, and how
    /// many playlists it holds.
    folder: Option<(String, bool, usize)>,
    /// How deep inside folders the row sits, for the indent.
    depth: u8,
}

impl Entry {
    fn plain() -> Self {
        Self {
            image: None,
            grid_image: None,
            name: String::new(),
            subtitle: String::new(),
            grid_subtitle: String::new(),
            page: Page::Home,
            uri: String::new(),
            round: false,
            liked: false,
            owned: false,
            editable: false,
            playlist_index: None,
            folder: None,
            depth: 0,
        }
    }

    fn ordering_key(&self) -> &str {
        if self.liked {
            LIKED_SONGS_KEY
        } else {
            &self.uri
        }
    }
}

/// The context a library row plays, matching the cover play button and the
/// right-click menu. Liked Songs has no URI of its own and plays the
/// account's collection instead.
fn entry_play_uri<'a>(app: &App, entry: &'a Entry) -> Option<std::borrow::Cow<'a, str>> {
    if entry.liked {
        app.user
            .as_ref()
            .map(|user| std::borrow::Cow::Owned(crate::link::liked_songs_uri(&user.id)))
    } else if entry.uri.is_empty() {
        None
    } else {
        Some(std::borrow::Cow::Borrowed(&entry.uri))
    }
}

fn entry_is_playing_context(entry: &Entry, context: Option<&str>) -> bool {
    if entry.liked {
        context.is_some_and(|context| context.ends_with(":collection"))
    } else {
        !entry.uri.is_empty() && context == Some(entry.uri.as_str())
    }
}

fn cover_play_button(
    app: &mut App,
    ui: &mut egui::Ui,
    entry: &Entry,
    index: usize,
    cover_rect: Rect,
    parent: &egui::Response,
    current_context: bool,
) -> bool {
    let Some(uri) = entry_play_uri(app, entry) else {
        return false;
    };
    // The control pauses only while this context is actually playing; a
    // paused one keeps the play glyph, but pressing it resumes in place
    // instead of restarting the context.
    let playing = current_context && app.believed_playing();
    let play = ui.interact(
        cover_rect,
        ui.scope_id().with(("library-cover-play", index)),
        Sense::click(),
    );
    let play_hover = play.hovered();
    if play_hover || parent.hovered() {
        let radius = if entry.round {
            (cover_rect.width() / 2.0).min(127.0) as u8
        } else {
            6
        };
        ui.painter().rect_filled(
            cover_rect,
            CornerRadius::same(radius),
            egui::Color32::from_black_alpha(120),
        );
        let icon = if playing {
            Icon::PauseFilled
        } else {
            Icon::PlayFilled
        };
        let icon_size = (cover_rect.width() * 0.24).clamp(18.0, 26.0);
        icon.image(
            if play_hover {
                app.palette.accent
            } else {
                egui::Color32::WHITE
            },
            icon_size,
        )
        .paint_at(
            ui,
            Rect::from_center_size(
                cover_rect.center() + theme::play_glyph_offset(icon, icon_size),
                Vec2::splat(icon_size),
            ),
        );
    }
    if !play.clicked() {
        return false;
    }
    // The first click of a double click plays; the second must not play again.
    if !play.double_clicked() {
        if current_context {
            app.actions.push(Action::TogglePlay);
        } else {
            app.actions.push(Action::PlayContext {
                uri: uri.into_owned(),
                offset_uri: None,
                offset_index: None,
            });
        }
    }
    true
}

fn grid_play_rect(cover_rect: Rect) -> Rect {
    let size = (cover_rect.width() * 0.3).clamp(32.0, 44.0);
    let inset = LIBRARY_ITEM_PADDING + size / 2.0;
    Rect::from_center_size(
        pos2(cover_rect.right() - inset, cover_rect.bottom() - inset),
        Vec2::splat(size),
    )
}

fn grid_pin_rect(cover_rect: Rect) -> Rect {
    Rect::from_center_size(cover_rect.left_top() + Vec2::splat(12.0), Vec2::splat(20.0))
}

fn grid_play_button(
    app: &mut App,
    ui: &mut egui::Ui,
    entry: &Entry,
    cover_rect: Rect,
    parent: &egui::Response,
    playing_here: bool,
) -> bool {
    let Some(uri) = entry_play_uri(app, entry) else {
        return false;
    };
    let rect = grid_play_rect(cover_rect);
    let size = rect.width();
    let button = ui.interact(
        rect,
        ui.scope_id().with("library-grid-play"),
        Sense::click(),
    );
    let playing = playing_here && app.believed_playing();
    button.widget_info(|| {
        let label = if playing {
            // Translators: The play button on a Library card. {name} is the playlist, album, artist, or podcast.
            gettext(app.locale, "Pause {name}")
        } else {
            // Translators: The play button on a Library card. {name} is the playlist, album, artist, or podcast.
            gettext(app.locale, "Play {name}")
        }
        .replace("{name}", &entry.name);
        egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label)
    });
    if parent.hovered() || playing_here || button.has_focus() {
        let fill = if button.hovered() {
            app.palette.accent_hover
        } else {
            app.palette.accent
        };
        ui.painter().add(
            egui::epaint::Shadow {
                offset: [0, 4],
                blur: 12,
                spread: 0,
                color: egui::Color32::from_black_alpha(90),
            }
            .as_shape(rect, egui::CornerRadius::same(127)),
        );
        ui.painter().circle_filled(rect.center(), size / 2.0, fill);
        let icon = if playing {
            Icon::PauseFilled
        } else {
            Icon::PlayFilled
        };
        let icon_size = size * 0.42;
        icon.image(app.palette.on_accent, icon_size).paint_at(
            ui,
            Rect::from_center_size(
                rect.center() + theme::play_glyph_offset(icon, icon_size),
                Vec2::splat(icon_size),
            ),
        );
    }
    if !button.clicked() {
        return false;
    }
    if playing_here {
        app.actions.push(Action::TogglePlay);
    } else {
        app.actions.push(Action::PlayContext {
            uri: uri.into_owned(),
            offset_uri: None,
            offset_index: None,
        });
    }
    true
}

fn finish_entry_interaction(
    app: &mut App,
    ui: &mut egui::Ui,
    response: &egui::Response,
    entry: &Entry,
    cover_took_click: bool,
    custom_order: bool,
    drop_allowed: bool,
) {
    if response.hovered()
        && let Some(image) = &entry.image
    {
        app.actions.push(Action::PrepareTint(image.clone()));
    }
    if !entry.ordering_key().is_empty() && response.drag_started_by(egui::PointerButton::Primary) {
        egui::DragAndDrop::set_payload(
            ui.ctx(),
            DragEntry {
                uri: entry.ordering_key().to_string(),
                title: entry.name.clone(),
                image: entry.image.clone(),
            },
        );
    }
    if drop_allowed
        && (entry.liked || entry.editable)
        && egui::DragAndDrop::has_payload_of_type::<DragTrack>(ui.ctx())
        && let Some(track) = response.dnd_release_payload::<DragTrack>()
    {
        if entry.liked {
            app.actions.push(Action::SetSavedMany {
                uris: track
                    .items
                    .iter()
                    .map(|item| item.uri().to_string())
                    .collect(),
                saved: true,
            });
        } else if let Page::Playlist(id) = &entry.page {
            app.actions.push(Action::AddToPlaylist {
                playlist_id: id.clone(),
                playlist_name: entry.name.clone(),
                items: track.items.clone(),
            });
        }
    }
    if drop_allowed
        && (entry.liked || entry.editable)
        && egui::DragAndDrop::has_payload_of_type::<DragAlbum>(ui.ctx())
        && let Some(album) = response.dnd_release_payload::<DragAlbum>()
    {
        let target = if entry.liked {
            Some(AlbumAddTarget::LikedSongs)
        } else if let Page::Playlist(id) = &entry.page {
            Some(AlbumAddTarget::Playlist {
                id: id.clone(),
                name: entry.name.clone(),
                position: None,
            })
        } else {
            None
        };
        if let Some(target) = target {
            app.actions.push(Action::AddAlbumToTarget {
                album: album.as_ref().clone(),
                target,
            });
        }
    }
    theme::focus_ring(ui, response);
    if response.clicked() && !cover_took_click {
        if let Some((folder_id, _, _)) = &entry.folder {
            app.actions
                .push(Action::ToggleLibraryFolder(folder_id.clone()));
        } else {
            app.actions.push(Action::Open(entry.page.clone()));
        }
    }
    if !app.settings.sidebar_grid
        && response.double_clicked()
        && entry.folder.is_none()
        && !cover_took_click
        && let Some(uri) = entry_play_uri(app, entry)
    {
        app.actions.push(Action::PlayContext {
            uri: uri.into_owned(),
            offset_uri: None,
            offset_index: None,
        });
    }
    entry_menu(app, response, entry, custom_order);
    crate::autoscroll::row(ui, response);
}

fn dragging_playlist_add(ctx: &egui::Context) -> bool {
    egui::DragAndDrop::has_payload_of_type::<DragTrack>(ctx)
        || egui::DragAndDrop::has_payload_of_type::<DragAlbum>(ctx)
}

fn accepts_playlist_add_drop(ctx: &egui::Context, entry: &Entry) -> bool {
    (entry.liked || entry.editable) && dragging_playlist_add(ctx)
}

fn liked_entry(app: &App) -> Entry {
    let liked_total = app.liked_songs_total();
    let subtitle = match liked_total {
        Some(total) => app.locale.liked_song_count(total),
        None => gettext(app.locale, "Playlist").into_owned(),
    };
    let grid_subtitle = liked_total.map_or_else(String::new, |total| app.locale.song_count(total));
    Entry {
        image: None,
        grid_image: None,
        name: gettext(app.locale, "Liked Songs").into_owned(),
        subtitle,
        grid_subtitle,
        page: Page::LikedSongs,
        uri: String::new(),
        round: false,
        liked: true,
        owned: false,
        editable: false,
        playlist_index: None,
        folder: None,
        depth: 0,
    }
}

pub(crate) fn selected_sort(app: &App, shelf: Filter) -> LibrarySort {
    if let Some(sort) = app.settings.library_sort.get(&shelf).copied()
        && sort.supports(shelf)
    {
        return sort;
    }
    if shelf != Filter::Playlists {
        LibrarySort::Library
    } else if !app.settings.sidebar_order.is_empty() {
        LibrarySort::Local
    } else if app
        .rootlist
        .iter()
        .any(|row| matches!(row, crate::player::RootlistEntry::FolderStart { .. }))
    {
        LibrarySort::Spotify
    } else {
        LibrarySort::RecentlyPlayed
    }
}

/// Offer only the sort modes supported by this shelf and queue the selected change.
fn sort_menu(app: &mut App, ui: &mut egui::Ui, shelf: Filter, selected: LibrarySort) {
    let locale = app.locale;
    let labels = [
        (LibrarySort::Library, gettext(locale, "Library order")),
        (
            LibrarySort::RecentlyPlayed,
            gettext(locale, "Recently played"),
        ),
        (LibrarySort::Name, gettext(locale, "Name")),
        (
            LibrarySort::RecentlyAdded,
            gettext(locale, "Recently added"),
        ),
        (LibrarySort::Local, gettext(locale, "Local custom order")),
        (
            LibrarySort::Spotify,
            gettext(locale, "Spotify custom order"),
        ),
    ];
    let label = &labels
        .iter()
        .find(|(sort, _)| *sort == selected)
        .expect("sort label")
        .1;
    let response = ui.add(
        egui::Button::image_and_text(
            Icon::ChevronDown.image(app.palette.text, 15.0),
            egui::RichText::new(label.as_ref()).font(theme::medium(13.0)),
        )
        .wrap()
        .fill(app.palette.surface)
        .corner_radius(12)
        .min_size(vec2(0.0, 28.0)),
    );
    fastframe_ui::Menu::new().show(&response, |ui| {
        for (sort, label) in &labels {
            if !sort.supports(shelf)
                || (*sort == LibrarySort::Library && shelf == Filter::Playlists)
                || (*sort == LibrarySort::Local && app.settings.sidebar_order.is_empty())
            {
                continue;
            }
            if ui
                .add(fastframe_ui::MenuItem::new(label.as_ref()).checked(*sort == selected))
                .clicked()
            {
                app.actions
                    .push(Action::SetLibrarySort { shelf, sort: *sort });
            }
        }
    });
}

// Keep the library content at one reading width while the shell's edge moves.
// Interactions, grid columns, scroll offsets and resize history must not be
// rebuilt as a new panel each time the sidebar crosses a clipping boundary.
const SIDEBAR_ID: &str = "sidebar";
const SIDEBAR_MAX_WIDTH: f32 = 600.0;

#[derive(Clone, Copy)]
struct Slide {
    from: f32,
    fraction: f32,
    target_open: bool,
    start: f64,
    duration: f32,
    last: f64,
    frame: u64,
}

impl Slide {
    fn settled(target_open: bool, timing: super::drawer::FrameTime) -> Self {
        let fraction = if target_open { 1.0 } else { 0.0 };
        Self {
            from: fraction,
            fraction,
            target_open,
            start: timing.now,
            duration: 0.0,
            last: timing.now,
            frame: timing.frame,
        }
    }

    fn advance(&mut self, target_open: bool, timing: super::drawer::FrameTime) {
        if timing.should_snap(self.last, self.frame) {
            *self = Self::settled(target_open, timing);
            return;
        }
        let target = if target_open { 1.0 } else { 0.0 };
        if target_open != self.target_open {
            self.target_open = target_open;
            self.from = self.fraction;
            self.start = timing.start(self.last);
            let total = if target_open { 0.185 } else { 0.150 };
            self.duration = total * (target - self.from).abs().sqrt();
        }
        if self.duration > 0.0 {
            let t = ((timing.now - self.start) / f64::from(self.duration)) as f32;
            if t < 1.0 {
                self.fraction = self.from + (target - self.from) * super::drawer::ease(t);
            } else {
                self.fraction = target;
                self.duration = 0.0;
            }
        } else {
            self.fraction = target;
        }
        self.last = timing.now;
        self.frame = timing.frame;
    }
}

fn slide_id() -> Id {
    Id::unique("library-sidebar-slide")
}

#[derive(Clone, Copy)]
pub(super) struct Presentation {
    pub fraction: f32,
    moving: bool,
    interactive: bool,
}

impl Presentation {
    fn open() -> Self {
        Self {
            fraction: 1.0,
            moving: false,
            interactive: true,
        }
    }
}

/// Zero when closed, one when open; updated by the main layout before it
/// draws the top bar. Standalone previews fall back to their requested state.
pub(super) fn visible_fraction(ctx: &egui::Context, target_open: bool) -> f32 {
    let frame = ctx.cumulative_frame_nr();
    ctx.data(|data| data.get_temp::<Slide>(slide_id()))
        .filter(|state| state.frame == frame)
        .map_or(if target_open { 1.0 } else { 0.0 }, |state| state.fraction)
}

pub(super) fn animate(
    ctx: &egui::Context,
    target_open: bool,
    timing: super::drawer::FrameTime,
) -> Presentation {
    let state = ctx.data_mut(|data| {
        let state =
            data.get_temp_mut_or_insert_with(slide_id(), || Slide::settled(target_open, timing));
        state.advance(target_open, timing);
        *state
    });
    if state.duration > 0.0 {
        ctx.request_repaint();
    }
    Presentation {
        fraction: visible_fraction(ctx, target_open),
        moving: state.duration > 0.0,
        interactive: target_open,
    }
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let beside = if app.show_queue_panel || app.show_lyrics_panel || app.show_friends_panel {
        theme::SIDE_PANEL_MIN_WIDTH
    } else {
        0.0
    };
    let page_room = super::topbar::least_width(ui.ctx());
    show_beside(app, ui, beside, page_room, Presentation::open());
}

pub(super) fn show_beside(
    app: &mut App,
    ui: &mut egui::Ui,
    beside: f32,
    page_room: f32,
    presentation: Presentation,
) {
    if presentation.fraction <= 0.0 {
        // The remaining panels and the page keep their widget IDs.
        ui.skip_ahead_auto_ids(1);
        return;
    }
    let palette = app.palette;
    let expanded_art = has_expanded_art(app);
    let floating_art = app.settings.sidebar_grid && expanded_art;
    // The traffic lights float over the top-left of the sidebar now, so the
    // first nav row has to start below them.
    let top = 12.0 + theme::titlebar_inset(ui.ctx()) + super::linux_left_controls_inset(ui.ctx());
    let room = ui.available_width() - page_room - beside;
    let chosen = app.settings.sidebar_width;
    let fitted = chosen.clamp(
        super::SIDEBAR_MIN_WIDTH,
        room.clamp(super::SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH),
    );
    let panel = egui::Panel::left(SIDEBAR_ID)
        .show_separator_line(false)
        .frame(Frame::new().fill(palette.panel));
    let fit = (!presentation.moving).then(|| {
        super::yielding_panel(
            ui,
            SIDEBAR_ID,
            super::SIDEBAR_MIN_WIDTH..=SIDEBAR_MAX_WIDTH,
            chosen,
            room,
        )
    });
    let panel = if let Some(fit) = &fit {
        panel.default_size(chosen).size_range(fit.range.clone())
    } else {
        panel
            .exact_size(fitted * presentation.fraction)
            .resizable(false)
    };
    let response = panel.show(ui, |ui| {
        ui.take_available_space();
        let visible = ui.max_rect();
        // The shelf's edge does the large movement. Let text and artwork drift
        // only a few points into place so a half-open shelf already shows its
        // items, not just the empty trailing side of a translated wide grid.
        let content_slide = 24.0 * (1.0 - presentation.fraction);
        let natural_left = visible.left() - content_slide;
        let natural_right = if presentation.moving {
            natural_left + fitted
        } else {
            visible.right()
        };
        let rect = Rect::from_min_max(
            pos2(
                natural_left + 12.0,
                (visible.top() + top).min(visible.bottom()),
            ),
            pos2(
                natural_right - 8.0,
                visible.bottom() - if expanded_art { 0.0 } else { 8.0 },
            ),
        );
        let mut body = ui.new_child(
            UiBuilder::new()
                .id_salt("library-body")
                .layout(Layout::top_down(Align::Min))
                .max_rect(rect),
        );
        // Only the shell's visible strip may paint or receive input.
        // Leave enough of the opening controls visible before enabling them.
        let opacity = body.opacity() * presentation.fraction.sqrt();
        if !presentation.interactive || visible.width() < 44.0 {
            body.disable();
        }
        body.set_opacity(opacity);
        let art_rect = expanded_art.then(|| expanded_art_rect(&body));
        if let Some(rect) = art_rect.filter(|_| !floating_art) {
            reserve_expanded_art(&mut body, rect);
        }
        contents(app, &mut body, art_rect.filter(|_| floating_art));
        if let Some(rect) = art_rect {
            if floating_art {
                paint_grid_art_mask(app, &body, rect);
                if presentation.moving {
                    // The still cover hides the grid behind it. While the
                    // cover is fading, use the shell's unfaded painter under
                    // the art face so text and covers don't ghost through.
                    let backing = palette.window.to_opaque().blend(palette.panel);
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(8), backing);
                }
            }
            paint_expanded_art(app, &mut body, rect);
        }
    });
    let width = response.response.rect.width();
    if let Some(fit) = fit
        && (width - chosen).abs() > 1.0
        && super::panel_width_chosen(ui, SIDEBAR_ID, &fit)
    {
        app.settings.sidebar_width = width;
        app.actions.push(Action::SettingsChanged);
    }
}

fn expanded_art_rect(ui: &egui::Ui) -> Rect {
    let side = expanded_art_side(ui);
    Rect::from_min_size(
        pos2(
            ui.max_rect().left(),
            ui.max_rect().bottom() - EXPANDED_ART_GAP - side,
        ),
        Vec2::splat(side),
    )
}

fn reserve_expanded_art(ui: &mut egui::Ui, rect: Rect) {
    egui::Panel::bottom("sidebar-art-space")
        .exact_size(rect.height() + EXPANDED_ART_GAP)
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new())
        .show(ui, |_| {});
}

/// In grid mode content continues behind the shared fixed artwork.
fn paint_grid_art_mask(app: &App, ui: &egui::Ui, rect: Rect) {
    let bottom_fade_rect = Rect::from_min_max(
        pos2(ui.max_rect().left(), rect.bottom() - 64.0),
        pos2(ui.max_rect().right(), rect.bottom()),
    );
    super::widgets::paint_vertical_gradient(
        ui,
        bottom_fade_rect,
        egui::Color32::TRANSPARENT,
        app.palette.panel,
    );
    ui.painter().rect_filled(
        Rect::from_min_max(
            pos2(ui.max_rect().left(), rect.bottom()),
            ui.max_rect().right_bottom(),
        ),
        0.0,
        app.palette.panel,
    );
}

fn has_expanded_art(app: &App) -> bool {
    app.settings.art_expanded
        && app
            .now_playing()
            .is_some_and(|now| now.art_url.is_some() || now.art_small.is_some())
}

fn expanded_art_side(ui: &egui::Ui) -> f32 {
    ui.max_rect()
        .width()
        .min(ui.max_rect().height() * 0.45)
        .max(80.0)
}

fn paint_expanded_art(app: &mut App, ui: &mut egui::Ui, rect: Rect) {
    let Some(now) = app.now_playing() else {
        return;
    };
    let Some(url) = now.art_url.clone().or_else(|| now.art_small.clone()) else {
        return;
    };
    let album_id = now.album_id.clone();
    let show_id = now.show_id.clone();
    let palette = app.palette;
    ui.painter().add(
        egui::epaint::Shadow {
            offset: [0, 0],
            blur: 28,
            spread: 0,
            color: egui::Color32::from_black_alpha(if palette.dark { 120 } else { 40 }),
        }
        .as_shape(rect, egui::CornerRadius::same(8)),
    );
    super::widgets::playing_cover(
        ui,
        &palette,
        app.backend.art(),
        "sidebar-art",
        Some(&url),
        rect,
        8.0,
    );
    let art = ui.interact(rect, egui::Id::unique("sidebar-art"), Sense::click());
    let chevron_rect = Rect::from_center_size(
        pos2(rect.right() - 16.0, rect.top() + 16.0),
        Vec2::splat(20.0),
    );
    let over_chevron = ui.rect_contains_pointer(chevron_rect);
    if art.hovered() || over_chevron {
        let chevron = ui.interact(
            chevron_rect,
            egui::Id::unique("sidebar-art-collapse"),
            Sense::click(),
        );
        ui.painter().circle_filled(
            chevron_rect.center(),
            10.0,
            palette.panel.gamma_multiply(0.9),
        );
        Icon::ChevronDown.image(palette.text, 14.0).paint_at(
            ui,
            Rect::from_center_size(chevron_rect.center(), Vec2::splat(14.0)),
        );
        if chevron.clicked() {
            app.settings.art_expanded = false;
            app.actions.push(Action::SettingsChanged);
        }
    }
    if art.clicked() && !over_chevron {
        if let Some(id) = album_id {
            app.actions.push(Action::Open(Page::Album(id)));
        } else if let Some(id) = show_id {
            app.actions.push(Action::Open(Page::Show(id)));
        }
    }
}

/// The artwork widths a row and a grid card ask for on this display.
#[derive(Clone, Copy)]
struct EntryArt {
    row: u32,
    grid: u32,
}

impl EntryArt {
    fn of(app: &App) -> Self {
        Self {
            row: app.art_px(ROW_ART),
            grid: app.art_px(super::widgets::CARD_ART),
        }
    }
}

fn playlist_entry(
    locale: Locale,
    playlist: &crate::api::models::Playlist,
    index: usize,
    user_id: &str,
    editable: bool,
    depth: u8,
    art: EntryArt,
) -> Entry {
    Entry {
        image: pick_image(&playlist.images, art.row).map(str::to_string),
        grid_image: pick_image(&playlist.images, art.grid).map(str::to_string),
        name: playlist.name.clone(),
        // Translators: {owner} is the name of the playlist's owner.
        subtitle: gettext(locale, "Playlist • {owner}").replace("{owner}", playlist.owner_name()),
        grid_subtitle: playlist.owner_name().to_string(),
        page: Page::Playlist(playlist.id.clone()),
        uri: playlist.uri.clone(),
        round: false,
        liked: false,
        owned: playlist.owned_by(user_id),
        editable,
        playlist_index: Some(index),
        folder: None,
        depth,
    }
}

fn nav_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    icon: Icon,
    label: &str,
    active: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let color = if active || response.hovered() {
            palette.text
        } else {
            palette.secondary
        };
        let icon_rect =
            Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), Vec2::splat(22.0));
        icon.image(color, 22.0).paint_at(ui, icon_rect);
        ui.painter().text(
            pos2(rect.left() + 46.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            theme::bold(15.0),
            color,
        );
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), active, label)
    });
    theme::focus_ring(ui, &response);
    response
}

/// Draw Library navigation, shelf controls, search, and the visible rows.
/// Playlist ownership and text filters are applied before ordering and pin placement.
fn contents(app: &mut App, ui: &mut egui::Ui, grid_art: Option<Rect>) {
    let palette = app.palette;
    let page = app.page().clone();
    let locale = app.locale;
    ui.add_space(4.0);
    if nav_row(
        ui,
        &palette,
        Icon::House,
        &gettext(locale, "Home"),
        page == Page::Home,
    )
    .clicked()
    {
        app.actions.push(Action::Open(Page::Home));
    }
    if nav_row(
        ui,
        &palette,
        Icon::Search,
        &gettext(locale, "Search"),
        page == Page::Search,
    )
    .clicked()
    {
        app.actions.push(Action::FocusSearch);
    }
    ui.add_space(10.0);
    ui.painter().hline(
        ui.max_rect().x_range().shrink(4.0),
        ui.cursor().top(),
        egui::Stroke::new(1.0, palette.outline),
    );
    ui.add_space(10.0);

    let filter_id = egui::Id::unique("sidebar-filter");
    let mut filter = ui
        .data(|data| data.get_temp::<Filter>(filter_id))
        .unwrap_or_default();
    let show_search_id = egui::Id::unique("sidebar-show-search");
    let mut show_search = ui
        .data(|data| data.get_temp::<bool>(show_search_id))
        .unwrap_or(false);

    let mut focus_search = false;

    ui.horizontal(|ui| {
        ui.add_space(6.0);
        theme::icon(ui, Icon::Library, 22.0, palette.secondary);
        ui.add_space(2.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if theme::icon_button(
                ui,
                Icon::PanelLeft,
                16.0,
                palette.secondary,
                palette.text,
                super::keys::platform_shortcut(
                    &gettext(locale, "Hide sidebar (Ctrl+B)"),
                    &gettext(locale, "Hide sidebar (Cmd+B)"),
                ),
            )
            .clicked()
            {
                app.actions.push(Action::ToggleSidebar);
            }
            let grid = app.settings.sidebar_grid;
            let (icon, label) = if grid {
                (Icon::LayoutList, gettext(locale, "Show as list"))
            } else {
                (Icon::LayoutGrid, gettext(locale, "Show as grid"))
            };
            if theme::icon_button(ui, icon, 16.0, palette.secondary, palette.text, &label).clicked()
            {
                app.actions.push(Action::SetLibraryGrid(!grid));
            }
            // One item never deserved a menu: the plus creates directly.
            if theme::icon_button(
                ui,
                Icon::Plus,
                16.0,
                palette.secondary,
                palette.text,
                &gettext(locale, "Create a playlist"),
            )
            .clicked()
            {
                app.actions.push(Action::ShowDialog(Dialog::CreatePlaylist {
                    name: String::new(),
                    public: false,
                    add_uris: Vec::new(),
                }));
            }
            if theme::icon_button(
                ui,
                Icon::Search,
                16.0,
                palette.secondary,
                palette.text,
                &gettext(locale, "Search Your Library"),
            )
            .clicked()
            {
                show_search = !show_search;
                if show_search {
                    focus_search = true;
                } else {
                    app.library.filter.clear();
                }
            }
            // The buttons come first; the heading takes the space left,
            // a little smaller where a translation runs long, and gives way
            // to them in the narrowest sidebar, where the icon still names
            // the section.
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let heading = gettext(locale, "Library");
                let room = ui.available_width() - 6.0;
                let fits = [15.0, 14.0, 13.0].into_iter().find(|&size| {
                    ui.painter()
                        .layout_no_wrap(heading.to_string(), theme::bold(size), palette.text)
                        .size()
                        .x
                        <= room
                });
                if let Some(size) = fits {
                    theme::text(ui, heading, theme::bold(size), palette.text);
                }
            });
        });
    });
    ui.add_space(6.0);

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for (value, label) in [
            (Filter::Playlists, gettext(locale, "Playlists")),
            (Filter::Albums, gettext(locale, "Albums")),
            (Filter::Artists, gettext(locale, "Artists")),
            (Filter::Podcasts, gettext(locale, "Podcasts")),
        ] {
            if theme::soft_button(ui, &palette, None, &label, filter == value).clicked() {
                filter = value;
            }
        }
    });
    let sort = selected_sort(app, filter);
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        sort_menu(app, ui, filter, sort);
        if filter == Filter::Playlists {
            // Translators: Library filter for playlists created by the signed-in user.
            let label = gettext(locale, "By You");
            let by_you = app.settings.library_by_you;
            let response = theme::soft_button(ui, &palette, None, &label, by_you);
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), by_you, &*label)
            });
            if response.clicked() {
                app.actions.push(Action::SetLibraryByYou(!by_you));
            }
        }
    });
    ui.data_mut(|data| {
        data.insert_temp(filter_id, filter);
        data.insert_temp(show_search_id, show_search);
    });
    if show_search {
        ui.add_space(4.0);
        let response = super::widgets::search_field(
            ui,
            &palette,
            app.locale,
            egui::Id::unique("sidebar-search"),
            &mut app.library.filter,
            &gettext(locale, "Search in Your Library"),
            ui.available_width() - 4.0,
        );
        if focus_search {
            response.request_focus();
        }
    }
    ui.add_space(6.0);

    // Make sure the selected shelf is loading.
    match filter {
        Filter::Playlists => {}
        Filter::Albums => {
            if !app.library.albums.loading
                && app.library.albums.error.is_none()
                && (!app.library.albums.loaded_once
                    || (sort != LibrarySort::Library && app.library.albums.can_load_more()))
            {
                app.actions.push(Action::LoadMore(Page::Albums));
            }
        }
        Filter::Artists => {
            if !app.library.artists.loading
                && app.library.artists.error.is_none()
                && (!app.library.artists.loaded_once
                    || (sort != LibrarySort::Library && app.library.artists.can_load_more()))
            {
                app.actions.push(Action::LoadMore(Page::Artists));
            }
        }
        Filter::Podcasts => {
            if !app.library.shows.loading
                && app.library.shows.error.is_none()
                && (!app.library.shows.loaded_once
                    || (sort != LibrarySort::Library && app.library.shows.can_load_more()))
            {
                app.actions.push(Action::LoadMore(Page::Podcasts));
            }
        }
    }

    let needle = app.library.filter.trim().to_lowercase();
    let projection = projected_rows(app, ui.ctx(), filter, sort, &needle);
    let entries = &projection.rows;
    let pinned_rows = projection.pinned_rows;
    let mut loading = false;
    let mut error: Option<String> = None;
    let mut more_page: Option<Page> = None;
    match filter {
        Filter::Playlists => match &app.library.playlists {
            Loadable::Loaded(_) => {}
            Loadable::Loading | Loadable::NotLoaded => loading = true,
            Loadable::Failed(message) => error = Some(message.clone()),
        },
        Filter::Albums => {
            loading = app.library.albums.loading && app.library.albums.items.is_empty();
            error = app.library.albums.error.clone();
            if app.library.albums.error.is_none() && app.library.albums.can_load_more() {
                more_page = Some(Page::Albums);
            }
        }
        Filter::Artists => {
            loading = app.library.artists.loading && app.library.artists.items.is_empty();
            error = app.library.artists.error.clone();
            if app.library.artists.error.is_none() && app.library.artists.can_load_more() {
                more_page = Some(Page::Artists);
            }
        }
        Filter::Podcasts => {
            loading = app.library.shows.loading && app.library.shows.items.is_empty();
            error = app.library.shows.error.clone();
            if app.library.shows.error.is_none() && app.library.shows.can_load_more() {
                more_page = Some(Page::Podcasts);
            }
        }
    }

    let custom_order = filter == Filter::Playlists && sort == LibrarySort::Local;
    let playing_context = app.playing_context_uri();
    let context_playing = app.believed_playing();
    let current_page = app.page().clone();

    crate::autoscroll::show(
        ui,
        "sidebar-list",
        egui::ScrollArea::vertical().auto_shrink([false, false]),
        egui::Vec2b::new(false, true),
        |ui| {
            if egui::DragAndDrop::has_payload_of_type::<DragTrack>(ui.ctx())
                || egui::DragAndDrop::has_payload_of_type::<DragAlbum>(ui.ctx())
                || egui::DragAndDrop::has_payload_of_type::<DragEntry>(ui.ctx())
            {
                super::widgets::scroll_during_drag(ui);
            }
            if loading {
                super::widgets::loading_row(ui, &palette, app.locale);
            }
            if let Some(error) = &error {
                super::widgets::error_row(ui, app, error, None);
            }
            if entries.is_empty() && !loading && error.is_none() {
                ui.add_space(12.0);
                theme::subtle(
                    ui,
                    &palette,
                    &if needle.is_empty() {
                        gettext(app.locale, "Nothing here yet.")
                    } else {
                        gettext(app.locale, "No matches.")
                    },
                );
            }
            if app.settings.sidebar_grid {
                library_grid(
                    app,
                    ui,
                    entries,
                    filter,
                    custom_order,
                    pinned_rows,
                    grid_art,
                );
                if let Some(page) = more_page {
                    super::widgets::load_more_when_near_end(ui, app, page, true);
                }
                ui.add_space(grid_art.map_or(0.0, |rect| ui.max_rect().bottom() - rect.top()));
                return;
            }

            let compact = app.settings.sidebar_compact;
            let row_height = if compact {
                COMPACT_ROW_HEIGHT
            } else {
                DEFAULT_ROW_HEIGHT
            };
            // Calculate drop positions from fixed row height because rows shift
            // before drawing.
            let list_top = ui.cursor().top();
            let pointer = ui.ctx().pointer_latest_pos().filter(|pos| {
                ui.clip_rect().contains(*pos) && ui.rect_contains_pointer(ui.clip_rect())
            });
            let dragging_addition = dragging_playlist_add(ui.ctx());
            let drop_target = dragging_addition
                .then_some(pointer)
                .flatten()
                .map(|pos| ((pos.y - list_top) / row_height).floor())
                .filter(|row| *row >= 0.0 && *row < entries.len() as f32)
                .map(|row| row as usize)
                .filter(|row| entries[*row].accepts_drop(app));
            // Sidebar entries, including Liked Songs, drop between rows.
            let reordering = egui::DragAndDrop::has_payload_of_type::<DragEntry>(ui.ctx());
            let reorder_slot = reordering.then_some(pointer).flatten().map(|pos| {
                (((pos.y - list_top) / row_height).round().max(0.0) as usize).min(entries.len())
            });
            let art = app.backend.art().clone();
            super::widgets::virtual_rows(ui, entries.len(), row_height, |ui, index| {
                let entry = &entries[index].entry(app);
                if !app.settings.sidebar_compact
                    && let Some(image) = &entry.image
                {
                    // Prepare the enlarged preview before this row is opened.
                    app.softened_covers.prepare(ui.ctx(), &art, image);
                }
                let droppable = accepts_playlist_add_drop(ui.ctx(), entry);
                let drop_hover = drop_target == Some(index);
                let active = entry.folder.is_none() && entry.page == current_page;
                // Liked Songs has no URI of its own here; Spotify plays it
                // as the account's collection context.
                let current = entry_is_playing_context(entry, playing_context.as_deref());
                let playing = context_playing && current;
                let pinned = index < pinned_rows;
                let (_, rect) = ui.allocate_space(vec2(ui.available_width(), row_height));
                let id = ui.scope_id().with((
                    "library-row",
                    &entry.uri,
                    entry.liked,
                    entry.folder.as_ref().map(|(id, _, _)| id),
                ));
                let response = ui.interact(rect, id, Sense::click_and_drag());
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::Button,
                        ui.is_enabled(),
                        active,
                        if let Some((_, collapsed, _)) = &entry.folder {
                            app.locale.folder_state_label(&entry.name, *collapsed)
                        } else {
                            entry.name.clone()
                        },
                    )
                });
                // Animate rows around the current track or entry drop target.
                let shift = ui.ctx().animate_value_with_time(
                    ui.scope_id().with(("drop-shift", index)),
                    if let Some(slot) = reorder_slot {
                        if index < slot { -4.0 } else { 4.0 }
                    } else {
                        match drop_target {
                            Some(target) if index < target => -4.0,
                            Some(target) if index > target => 4.0,
                            _ => 0.0,
                        }
                    },
                    crate::motion::seconds(ui.ctx(), 0.12),
                );
                let rect = rect.translate(vec2(0.0, shift));
                // Set when the cover play button takes a click, so a double
                // click on it does not also play from the row.
                let mut cover_took_click = false;
                if ui.is_rect_visible(rect) {
                    if active {
                        ui.painter()
                            .rect_filled(rect, CornerRadius::same(6), palette.surface);
                    } else if response.hovered() {
                        ui.painter().rect_filled(
                            rect,
                            CornerRadius::same(6),
                            palette.surface_hover.gamma_multiply(0.6),
                        );
                    }
                    if drop_hover {
                        ui.painter().rect_filled(
                            rect,
                            CornerRadius::same(6),
                            palette.accent.gamma_multiply(0.18),
                        );
                        ui.painter().rect_stroke(
                            rect,
                            CornerRadius::same(6),
                            egui::Stroke::new(1.5, palette.accent),
                            egui::StrokeKind::Inside,
                        );
                    }
                    let name_color = if playing {
                        palette.accent
                    } else {
                        palette.text
                    };
                    let indent = f32::from(entry.depth) * 14.0;
                    if let Some((_, collapsed, _)) = &entry.folder {
                        let chevron = if *collapsed {
                            Icon::ChevronRight
                        } else {
                            Icon::ChevronDown
                        };
                        let left = rect.left() + LIBRARY_ITEM_PADDING + indent;
                        chevron.image(palette.secondary, 16.0).paint_at(
                            ui,
                            Rect::from_center_size(
                                pos2(left + 8.0, rect.center().y),
                                Vec2::splat(16.0),
                            ),
                        );
                        Icon::Library.image(palette.secondary, 20.0).paint_at(
                            ui,
                            Rect::from_center_size(
                                pos2(left + 30.0, rect.center().y),
                                Vec2::splat(20.0),
                            ),
                        );
                        let text_left = left + 46.0;
                        let text_right = rect.right() - LIBRARY_ITEM_PADDING;
                        let painter = ui.painter().with_clip_rect(Rect::from_min_max(
                            pos2(text_left, rect.top()),
                            pos2(text_right, rect.bottom()),
                        ));
                        crate::bidi::paint_line(
                            &painter,
                            text_left,
                            text_right,
                            rect.center().y - if compact { 0.0 } else { 9.0 },
                            &entry.name,
                            theme::medium(if compact { 13.5 } else { 14.0 }),
                            name_color,
                        );
                        if !compact {
                            crate::bidi::paint_line(
                                &painter,
                                text_left,
                                text_right,
                                rect.center().y + 10.0,
                                &entry.subtitle,
                                theme::regular(12.5),
                                palette.secondary,
                            );
                        }
                    } else if compact {
                        let text_left = rect.left() + LIBRARY_ITEM_PADDING + indent;
                        let text_right = rect.right()
                            - if playing || pinned {
                                28.0
                            } else {
                                LIBRARY_ITEM_PADDING
                            };
                        let painter = ui.painter().with_clip_rect(Rect::from_min_max(
                            pos2(text_left, rect.top()),
                            pos2(text_right, rect.bottom()),
                        ));
                        crate::bidi::paint_line(
                            &painter,
                            text_left,
                            text_right,
                            rect.center().y,
                            &entry.name,
                            theme::medium(13.5),
                            name_color,
                        );
                    } else {
                        let cover_rect = Rect::from_center_size(
                            pos2(
                                rect.left() + LIBRARY_ITEM_PADDING + indent + 22.0,
                                rect.center().y,
                            ),
                            Vec2::splat(ROW_ART),
                        );
                        if entry.liked {
                            liked_cover(ui, cover_rect, 6.0);
                        } else {
                            super::widgets::paint_cover(
                                ui,
                                &palette,
                                entry.image.as_deref(),
                                cover_rect,
                                if entry.round { 22.0 } else { 6.0 },
                                if entry.round { Icon::User } else { Icon::Music },
                                Some(app.backend.art()),
                            );
                        }
                        let text_left = cover_rect.right() + 12.0;
                        let text_right = rect.right()
                            - if playing || pinned {
                                28.0
                            } else {
                                LIBRARY_ITEM_PADDING
                            };
                        let painter = ui.painter().with_clip_rect(Rect::from_min_max(
                            pos2(text_left, rect.top()),
                            pos2(text_right, rect.bottom()),
                        ));
                        crate::bidi::paint_line(
                            &painter,
                            text_left,
                            text_right,
                            rect.center().y - 9.0,
                            &entry.name,
                            theme::medium(14.0),
                            name_color,
                        );
                        crate::bidi::paint_line(
                            &painter,
                            text_left,
                            text_right,
                            rect.center().y + 10.0,
                            &entry.subtitle,
                            theme::regular(12.5),
                            palette.secondary,
                        );
                        // Hovering the art offers to play right from here.
                        cover_took_click = cover_play_button(
                            app, ui, entry, index, cover_rect, &response, current,
                        );
                    }
                    if playing {
                        let icon_rect = Rect::from_center_size(
                            pos2(rect.right() - 16.0, rect.center().y),
                            Vec2::splat(16.0),
                        );
                        Icon::Volume2
                            .image(palette.accent, 16.0)
                            .paint_at(ui, icon_rect);
                    } else if pinned {
                        let icon_rect = Rect::from_center_size(
                            pos2(rect.right() - 16.0, rect.center().y),
                            Vec2::splat(13.0),
                        );
                        Icon::Pin
                            .image(palette.secondary, 13.0)
                            .paint_at(ui, icon_rect);
                    }
                    // Rows that cannot accept a song or album step back a little.
                    if dragging_addition && !droppable {
                        ui.painter().rect_filled(
                            rect,
                            CornerRadius::same(6),
                            palette.panel.gamma_multiply(0.5),
                        );
                    }
                }
                finish_entry_interaction(
                    app,
                    ui,
                    &response,
                    entry,
                    cover_took_click,
                    custom_order,
                    true,
                );
            });
            if let Some(slot) = reorder_slot {
                // A line in the gap the rows opened, so the eye lands
                // where the row will.
                let y = list_top + slot as f32 * row_height;
                ui.painter().hline(
                    ui.max_rect().x_range().shrink(6.0),
                    y,
                    egui::Stroke::new(2.0, palette.accent),
                );
                if ui.input(|input| input.pointer.button_released(egui::PointerButton::Primary))
                    && let Some(drag) = egui::DragAndDrop::take_payload::<DragEntry>(ui.ctx())
                {
                    if filter == Filter::Playlists {
                        drop_playlist_row(app, entries, pinned_rows, slot, &drag.uri);
                    } else {
                        drop_row(app, entries, pinned_rows, slot, &drag.uri);
                    }
                }
            }
            if let Some(page) = more_page {
                super::widgets::load_more_when_near_end(ui, app, page, true);
            }
        },
    );
}

const EXPANDED_ART_GAP: f32 = 10.0;
const LIBRARY_ITEM_PADDING: f32 = 8.0;
/// The cover of a list row.
const ROW_ART: f32 = 44.0;
const GRID_MIN_CARD_WIDTH: f32 = 108.0;
const GRID_MAX_COLUMNS: usize = 4;
const GRID_TEXT_HEIGHT: f32 = 44.0;

#[derive(Clone, Copy)]
struct GridLayout {
    columns: usize,
    card_width: f32,
    card_height: f32,
    row_height: f32,
}

fn grid_layout(width: f32) -> GridLayout {
    let columns = ((width / GRID_MIN_CARD_WIDTH).floor() as usize).clamp(2, GRID_MAX_COLUMNS);
    let card_width = (width / columns as f32).max(1.0);
    let card_height = card_width + GRID_TEXT_HEIGHT;
    GridLayout {
        columns,
        card_width,
        card_height,
        row_height: card_height,
    }
}

fn paint_grid_text(
    ui: &egui::Ui,
    rect: Rect,
    text: &str,
    font: egui::FontId,
    color: egui::Color32,
) {
    let galley = crate::bidi::layout(
        ui.painter(),
        text,
        font,
        color,
        rect.width(),
        1,
        Some(crate::bidi::ELLIPSIS),
    );
    ui.painter()
        .galley(crate::bidi::galley_pos(rect, &galley), galley, color);
}

fn grid_reorder_slot(
    pointer: egui::Pos2,
    origin: egui::Pos2,
    layout: GridLayout,
    count: usize,
) -> usize {
    let row = ((pointer.y - origin.y) / layout.row_height)
        .floor()
        .max(0.0) as usize;
    let column = ((pointer.x - origin.x) / layout.card_width)
        .floor()
        .max(0.0)
        .min((layout.columns - 1) as f32) as usize;
    let after = pointer.x - origin.x - column as f32 * layout.card_width > layout.card_width / 2.0;
    (row * layout.columns + column + usize::from(after)).min(count)
}

fn library_grid(
    app: &mut App,
    ui: &mut egui::Ui,
    entries: &[Row],
    filter: Filter,
    custom_order: bool,
    pinned_rows: usize,
    grid_art: Option<Rect>,
) {
    if entries.is_empty() {
        return;
    }
    let palette = app.palette;
    let playing_context = app.playing_context_uri();
    let context_playing = app.believed_playing();
    let current_page = app.page().clone();
    let layout = grid_layout(ui.available_width());
    let origin = ui.cursor().min;
    let pointer = ui.ctx().pointer_latest_pos().filter(|pos| {
        ui.clip_rect().contains(*pos)
            && ui.rect_contains_pointer(ui.clip_rect())
            && !grid_art.is_some_and(|art| art.contains(*pos))
    });
    let dragging_addition = dragging_playlist_add(ui.ctx());
    let reordering = egui::DragAndDrop::has_payload_of_type::<DragEntry>(ui.ctx());
    let reorder_slot = reordering
        .then_some(pointer)
        .flatten()
        .map(|pointer| grid_reorder_slot(pointer, origin, layout, entries.len()));
    let row_count = entries.len().div_ceil(layout.columns);
    let grid_id = ui.unique_id().with("library-grid");

    super::widgets::virtual_rows(ui, row_count, layout.row_height, |ui, row| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let start = row * layout.columns;
            let end = (start + layout.columns).min(entries.len());
            for index in start..end {
                let entry = &entries[index].entry(app);
                let entry_id = (
                    entry.ordering_key(),
                    entry.liked,
                    entry.folder.as_ref().map(|(id, _, _)| id.as_str()),
                );
                ui.scope_builder(
                    egui::UiBuilder::new().scope_id(grid_id.with(entry_id)),
                    |ui| {
                        let active = entry.folder.is_none() && entry.page == current_page;
                        let playing_here =
                            entry_is_playing_context(entry, playing_context.as_deref());
                        let playing = context_playing && playing_here;
                        let pinned = index < pinned_rows;
                        let droppable = accepts_playlist_add_drop(ui.ctx(), entry);
                        let (rect, response) = ui.allocate_exact_size(
                            vec2(layout.card_width, layout.card_height),
                            Sense::click_and_drag(),
                        );
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::Role::Button,
                                ui.is_enabled(),
                                active,
                                if let Some((_, collapsed, _)) = &entry.folder {
                                    app.locale.folder_state_label(&entry.name, *collapsed)
                                } else {
                                    entry.name.clone()
                                },
                            )
                        });
                        let cover_rect = Rect::from_min_size(
                            rect.min + Vec2::splat(LIBRARY_ITEM_PADDING),
                            Vec2::splat(layout.card_width - LIBRARY_ITEM_PADDING * 2.0),
                        );
                        let mut cover_took_click = false;
                        if ui.is_rect_visible(rect) {
                            if active {
                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::same(6),
                                    palette.surface,
                                );
                            } else if response.hovered() {
                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::same(6),
                                    palette.surface_hover.gamma_multiply(0.6),
                                );
                            }
                            if entry.liked {
                                liked_cover(ui, cover_rect, 6.0);
                            } else if entry.folder.is_some() {
                                ui.painter().rect_filled(
                                    cover_rect,
                                    CornerRadius::same(6),
                                    palette.surface,
                                );
                                Icon::Library
                                    .image(palette.secondary, layout.card_width * 0.3)
                                    .paint_at(
                                        ui,
                                        Rect::from_center_size(
                                            cover_rect.center(),
                                            Vec2::splat(layout.card_width * 0.3),
                                        ),
                                    );
                            } else {
                                super::widgets::paint_cover(
                                    ui,
                                    &palette,
                                    entry.grid_image.as_deref().or(entry.image.as_deref()),
                                    cover_rect,
                                    if entry.round {
                                        layout.card_width / 2.0
                                    } else {
                                        6.0
                                    },
                                    if entry.round { Icon::User } else { Icon::Music },
                                    Some(app.backend.art()),
                                );
                            }

                            cover_took_click = grid_play_button(
                                app,
                                ui,
                                entry,
                                cover_rect,
                                &response,
                                playing_here,
                            );

                            let text_left = rect.left() + LIBRARY_ITEM_PADDING;
                            let text_width = (rect.width() - LIBRARY_ITEM_PADDING * 2.0).max(0.0);
                            paint_grid_text(
                                ui,
                                Rect::from_min_size(
                                    pos2(text_left, cover_rect.bottom() + 4.0),
                                    vec2(text_width, 18.0),
                                ),
                                &entry.name,
                                theme::medium(13.5),
                                if playing {
                                    palette.accent
                                } else {
                                    palette.text
                                },
                            );
                            paint_grid_text(
                                ui,
                                Rect::from_min_size(
                                    pos2(text_left, cover_rect.bottom() + 23.0),
                                    vec2(text_width, 17.0),
                                ),
                                &entry.grid_subtitle,
                                theme::regular(12.0),
                                palette.secondary,
                            );

                            if pinned {
                                let pin_rect = grid_pin_rect(cover_rect);
                                ui.painter().circle_filled(
                                    pin_rect.center(),
                                    pin_rect.width() / 2.0,
                                    egui::Color32::from_black_alpha(170),
                                );
                                Icon::Pin.image(egui::Color32::WHITE, 12.0).paint_at(
                                    ui,
                                    Rect::from_center_size(pin_rect.center(), Vec2::splat(12.0)),
                                );
                            }
                            if dragging_addition && !droppable {
                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::same(6),
                                    palette.panel.gamma_multiply(0.5),
                                );
                            } else if dragging_addition
                                && droppable
                                && pointer.is_some_and(|pos| rect.contains(pos))
                            {
                                ui.painter().rect_stroke(
                                    cover_rect,
                                    CornerRadius::same(6),
                                    egui::Stroke::new(2.0, palette.accent),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            if reorder_slot == Some(index) {
                                ui.painter().vline(
                                    rect.left(),
                                    rect.y_range(),
                                    egui::Stroke::new(2.0, palette.accent),
                                );
                            }
                            if index + 1 == entries.len() && reorder_slot == Some(entries.len()) {
                                ui.painter().vline(
                                    rect.right(),
                                    rect.y_range(),
                                    egui::Stroke::new(2.0, palette.accent),
                                );
                            }
                        }

                        finish_entry_interaction(
                            app,
                            ui,
                            &response,
                            entry,
                            cover_took_click,
                            custom_order,
                            pointer.is_some(),
                        );
                    },
                );
            }
        });
    });

    if let Some(slot) = reorder_slot
        && ui.input(|input| input.pointer.button_released(egui::PointerButton::Primary))
        && let Some(drag) = egui::DragAndDrop::take_payload::<DragEntry>(ui.ctx())
    {
        if filter == Filter::Playlists {
            drop_playlist_row(app, entries, pinned_rows, slot, &drag.uri);
        } else {
            drop_row(app, entries, pinned_rows, slot, &drag.uri);
        }
    }
}

fn entry_menu(app: &mut App, response: &egui::Response, entry: &Entry, custom_order: bool) {
    if !entry.uri.is_empty() {
        fastframe_ui::Menu::new().show_context(response, |ui| {
            let owned_playlist = entry
                .owned
                .then_some(entry.playlist_index)
                .flatten()
                .and_then(|index| {
                    app.library
                        .playlists
                        .get()
                        .and_then(|list| list.get(index))
                        .cloned()
                });
            super::widgets::context_menu_items(
                ui,
                app,
                &entry.uri,
                &entry.name,
                owned_playlist.as_ref(),
            );
            pin_menu(app, ui, entry.ordering_key());
            if custom_order
                && super::widgets::menu_item(
                    ui,
                    &app.palette,
                    Some(Icon::Clock),
                    &gettext(app.locale, "Sort by recently played"),
                )
            {
                app.actions.push(Action::SetLibrarySort {
                    shelf: Filter::Playlists,
                    sort: LibrarySort::RecentlyPlayed,
                });
            }
        });
    } else if entry.liked {
        fastframe_ui::Menu::new().show_context(response, |ui| {
            // The same width as every other menu; without it the menu
            // stretches as wide as the window.
            ui.ui().set_min_width(200.0);
            ui.ui().set_max_width(300.0);
            if super::widgets::menu_item(
                ui,
                &app.palette,
                Some(Icon::Play),
                &gettext(app.locale, "Play"),
            ) && let Some(user) = &app.user
            {
                app.actions.push(Action::PlayContext {
                    uri: crate::link::liked_songs_uri(&user.id),
                    offset_uri: None,
                    offset_index: None,
                });
            }
            pin_menu(app, ui, entry.ordering_key());
        });
    }
}

fn pin_menu(app: &mut App, ui: &mut fastframe_ui::MenuUi<'_>, key: &str) {
    let mut pins = app.settings.library_pins();
    let pinned = pins.iter().any(|held| held == key);
    let label = if pinned {
        gettext(app.locale, "Unpin")
    } else {
        gettext(app.locale, "Pin to top")
    };
    if super::widgets::menu_item(
        ui,
        &app.palette,
        Some(if pinned { Icon::PinOff } else { Icon::Pin }),
        &label,
    ) {
        if pinned {
            pins.retain(|held| held != key);
        } else {
            pins.push(key.to_string());
        }
        app.actions.push(Action::ArrangeLibrary {
            pinned: pins,
            playlist_order: None,
        });
    }
}

/// Drops within the pin block arrange pins. Below it, a drop unpins the
/// moved row and saves the full playlist arrangement at the chosen gap.
fn drop_playlist_row(app: &mut App, entries: &[Row], pinned_rows: usize, slot: usize, key: &str) {
    if key != LIKED_SONGS_KEY
        && !app
            .library
            .playlists
            .get()
            .is_some_and(|playlists| playlists.iter().any(|playlist| playlist.uri == key))
    {
        return;
    }
    let was_pinned = app.settings.library_pins().iter().any(|held| held == key);
    if slot < pinned_rows || (was_pinned && slot == pinned_rows) {
        drop_row(app, entries, pinned_rows, slot, key);
        return;
    }
    let mut pins = app.settings.library_pins();
    pins.retain(|held| held != key);
    let mut order = full_playlist_order(app);
    let anchor = entries
        .iter()
        .skip(slot)
        .find_map(|entry| {
            if let Some(id) = entry.folder_id(app) {
                // A drop before a collapsed folder precedes its first child
                // when switching to the flat local arrangement.
                let start = app.rootlist.iter().position(|row| matches!(row, crate::player::RootlistEntry::FolderStart { id: found, .. } if found == id))?;
                app.rootlist[start + 1..].iter().find_map(|row| match row {
                    crate::player::RootlistEntry::Playlist(held) if held != key && order.contains(held) => Some(held.as_str()),
                    _ => None,
                })
            } else {
                let held = entry.ordering_key(app);
                (!held.is_empty() && held != key).then_some(held)
            }
        })
        .map(str::to_string);
    order.retain(|held| held != key);
    let at = anchor
        .and_then(|anchor| order.iter().position(|held| *held == anchor))
        .unwrap_or(order.len());
    order.insert(at, key.to_string());
    app.actions.push(Action::ArrangeLibrary {
        pinned: pins,
        playlist_order: Some(order),
    });
}

/// Every unpinned loaded playlist in the selected shelf order, including
/// rows hidden by a search or collapsed folder. A drag snapshots this
/// whole arrangement before applying its new local position.
fn full_playlist_order(app: &App) -> Vec<String> {
    let Some(playlists) = app.library.playlists.get() else {
        return Vec::new();
    };
    let mut entries: Vec<_> = (0..playlists.len()).map(Row::playlist).collect();
    entries.push(Row::Liked);
    let pinned = order_entries(
        app,
        Filter::Playlists,
        selected_sort(app, Filter::Playlists),
        &mut entries,
    );
    entries
        .iter()
        .skip(pinned)
        .map(|entry| entry.ordering_key(app).to_string())
        .collect()
}

/// Reorders the pin block without disturbing pins on another shelf.
fn drop_row(app: &mut App, entries: &[Row], pinned_rows: usize, slot: usize, key: &str) {
    let mut pins = app.settings.library_pins();
    pins.retain(|held| held != key);
    if slot <= pinned_rows {
        let anchor = entries[..pinned_rows]
            .iter()
            .skip(slot)
            .map(|entry| entry.ordering_key(app))
            .find(|held| *held != key);
        let at = anchor
            .and_then(|anchor| pins.iter().position(|held| held == anchor))
            .unwrap_or(pins.len());
        pins.insert(at, key.to_string());
    }
    app.actions.push(Action::ArrangeLibrary {
        pinned: pins,
        playlist_order: None,
    });
}

/// The purple-to-blue Liked Songs tile.
pub fn liked_cover(ui: &egui::Ui, rect: Rect, radius: f32) {
    let texture_id = egui::Id::unique("liked-cover-gradient");
    let texture = ui
        .data(|data| data.get_temp::<egui::TextureHandle>(texture_id))
        .unwrap_or_else(|| {
            let size = 64;
            let lerp = |a: u8, b: u8, t: f32| (a as f32 + (b as f32 - a as f32) * t) as u8;
            let top_left = [0x45, 0x0a, 0xf5];
            let top_right = [0x6a, 0x3a, 0xe8];
            let bottom_left = [0x8e, 0x9f, 0xe5];
            let bottom_right = [0xc4, 0xef, 0xd9];
            let pixels = (0..size)
                .flat_map(|y| {
                    let y = y as f32 / (size - 1) as f32;
                    (0..size).map(move |x| {
                        let x = x as f32 / (size - 1) as f32;
                        egui::Color32::from_rgb(
                            lerp(
                                lerp(top_left[0], top_right[0], x),
                                lerp(bottom_left[0], bottom_right[0], x),
                                y,
                            ),
                            lerp(
                                lerp(top_left[1], top_right[1], x),
                                lerp(bottom_left[1], bottom_right[1], x),
                                y,
                            ),
                            lerp(
                                lerp(top_left[2], top_right[2], x),
                                lerp(bottom_left[2], bottom_right[2], x),
                                y,
                            ),
                        )
                    })
                })
                .collect();
            let texture = ui.ctx().load_texture(
                "liked-cover-gradient",
                egui::ColorImage::new([size, size], pixels),
                egui::TextureOptions::LINEAR,
            );
            ui.data_mut(|data| data.insert_temp(texture_id, texture.clone()));
            texture
        });
    egui::Image::new(&texture)
        .corner_radius(CornerRadius::same(radius.min(127.0) as u8))
        .paint_at(ui, rect);
    let size = rect.width() * 0.45;
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(size));
    Icon::HeartFilled
        .image(egui::Color32::WHITE, size)
        .paint_at(ui, icon_rect);
}

#[cfg(all(test, feature = "demo"))]
mod ordering_tests {
    use super::projection::{folder_rows, permute, playlist_rows};
    use super::*;
    use crate::api::models::Playlist;
    use crate::settings::Settings;

    const TEST_ART: EntryArt = EntryArt { row: 64, grid: 300 };

    /// Create an isolated demo application with deliberately nonalphabetical rows
    /// and known recent plays so ordering tests can distinguish each sort mode.
    fn app(name: &str) -> App {
        let root =
            std::env::temp_dir().join(format!("spotifast-order-{name}-{}", std::process::id()));
        let mut app = App::new(
            &crate::backend::Waker::default(),
            crate::paths::AppDirs {
                config: root.join("config"),
                state: root.join("state"),
                cache: root.join("cache"),
            },
            Settings::default(),
            crate::app::AppOptions {
                media_controls: false,
                restore_sign_in: false,
                tray: false,
                autostart: false,
            },
        );
        crate::demo::populate(&mut app);
        app.library.playlists = Loadable::Loaded(
            [
                ("a", "Zebra"),
                ("b", "Alpha"),
                ("c", "alpha"),
                ("d", "Beta"),
            ]
            .into_iter()
            .map(|(id, name)| Playlist {
                id: id.into(),
                name: name.into(),
                uri: format!("spotify:playlist:{id}"),
                ..Default::default()
            })
            .collect(),
        );
        app.recent_contexts = vec![uri("d"), uri("a")];
        app
    }

    /// Drain queued UI actions through the real handler before checking the
    /// resulting saved order, pin state, or filter preference.
    fn apply_actions(app: &mut App) {
        for action in std::mem::take(&mut app.actions) {
            app.apply(action, &egui::Context::default());
        }
    }

    /// Give a fixture playlist the same URI key used by rootlist order and pins.
    fn uri(id: &str) -> String {
        format!("spotify:playlist:{id}")
    }

    fn rows(app: &App) -> Vec<Row> {
        (0..app.library.playlists.get().unwrap().len())
            .map(Row::playlist)
            .collect()
    }
    fn view(app: &App, rows: &[Row]) -> Vec<Entry> {
        rows.iter().map(|row| row.entry(app)).collect()
    }
    /// Extract compact playlist IDs in display order for assertions.
    /// Liked Songs has an empty URI, so its position is represented by an empty ID.
    fn ids(entries: &[Entry]) -> Vec<&str> {
        entries
            .iter()
            .map(|entry| entry.uri.rsplit(':').next().unwrap())
            .collect()
    }

    /// Build a mixed library with two owned playlists, a foreign collaborative
    /// playlist, and an unknown owner, retaining their original library indices.
    fn ownership_app(name: &str) -> App {
        let mut app = app(name);
        let id = app.user_id().unwrap().to_string();
        let playlists = app.library.playlists.get_mut().unwrap();
        playlists[0].owner.id = Some(id.clone());
        playlists[1].owner.id = Some("someone-else".into());
        playlists[1].collaborative = true;
        playlists[2].owner.id = Some(id);
        // The last playlist has no known owner.
        app
    }

    /// Run the production playlist projection and ordering together so assertions
    /// observe the same filtered, sorted, and pinned rows as the sidebar.
    fn projected(app: &App, needle: &str) -> Vec<Entry> {
        let mut entries = Vec::new();
        playlist_rows(
            app,
            selected_sort(app, Filter::Playlists),
            needle,
            &mut entries,
        );
        order_entries(
            app,
            Filter::Playlists,
            selected_sort(app, Filter::Playlists),
            &mut entries,
        );
        view(app, &entries)
    }

    /// Verify that ownership filtering composes with search and pins while
    /// retaining source indices, sort selection, and the saved local arrangement.
    #[test]
    fn by_you_uses_account_ownership_and_composes_with_search_sort_and_pins() {
        let mut app = ownership_app("by-you");
        app.settings.sidebar_order = [uri("b"), uri("c"), uri("a"), uri("d")].to_vec();
        app.settings.pinned_contexts = [uri("b"), uri("a")].to_vec();
        app.apply(Action::SetLibraryByYou(true), &egui::Context::default());
        let entries = projected(&app, "");
        assert!(entries.iter().any(|entry| entry.liked));
        assert_eq!(
            ids(&entries)
                .into_iter()
                .filter(|id| !id.is_empty())
                .collect::<Vec<_>>(),
            ["a", "c"]
        );
        assert_eq!(
            entries
                .iter()
                .find(|entry| entry.uri == uri("c"))
                .unwrap()
                .playlist_index,
            Some(2)
        );
        assert_eq!(ids(&projected(&app, "alpha")), ["c"]);
        assert!(projected(&app, "no match").is_empty());
        app.settings
            .library_sort
            .insert(Filter::Playlists, LibrarySort::Name);
        assert_eq!(ids(&projected(&app, "alpha")), ["c"]);
        app.settings.pinned_contexts.clear();
        let named = projected(&app, "");
        assert_eq!(
            named
                .iter()
                .filter(|entry| !entry.liked)
                .map(|entry| entry.uri.as_str())
                .collect::<Vec<_>>(),
            [uri("c"), uri("a")]
        );
        app.apply(Action::SetLibraryByYou(false), &egui::Context::default());
        assert_eq!(projected(&app, "").len(), 5);
        assert_eq!(
            app.settings.sidebar_order,
            [uri("b"), uri("c"), uri("a"), uri("d")]
        );
        assert_eq!(selected_sort(&app, Filter::Playlists), LibrarySort::Name);
        app.backend.shutdown();
    }

    /// Ensure changing accounts reevaluates ownership and that missing or empty
    /// account identities never match playlists whose owners are unknown.
    #[test]
    fn by_you_rechecks_ownership_after_account_changes_and_keeps_missing_owners_out() {
        let mut app = ownership_app("by-you-account");
        app.settings.library_by_you = true;
        app.user.as_mut().unwrap().id = "someone-else".into();
        assert_eq!(ids(&projected(&app, "alpha")), ["b"]);
        app.user = None;
        assert!(projected(&app, "").iter().all(|entry| entry.liked));
        app.library.playlists.get_mut().unwrap()[3].owner.id = Some(String::new());
        assert!(projected(&app, "beta").is_empty());
        app.backend.shutdown();
    }

    /// Ensure the owned view keeps collapsed folders collapsed, hides folders
    /// left empty, and disabling it restores the tree without changing
    /// folder expansion state.
    #[test]
    fn by_you_keeps_collapsed_folders_and_hides_emptied_ones() {
        use crate::player::RootlistEntry;
        let mut app = ownership_app("by-you-folders");
        app.rootlist = vec![
            RootlistEntry::FolderStart {
                id: "folder".into(),
                name: "Folder".into(),
            },
            RootlistEntry::Playlist(uri("c")),
            RootlistEntry::FolderEnd,
            RootlistEntry::FolderStart {
                id: "empty".into(),
                name: "Empty".into(),
            },
            RootlistEntry::Playlist(uri("b")),
            RootlistEntry::FolderEnd,
        ];
        app.collapsed_folders = vec!["folder".into()];
        app.settings
            .library_sort
            .insert(Filter::Playlists, LibrarySort::Spotify);
        assert!(
            projected(&app, "")
                .iter()
                .any(|entry| entry.folder.is_some())
        );
        assert!(
            !projected(&app, "")
                .iter()
                .any(|entry| entry.uri == uri("c"))
        );
        app.settings.library_by_you = true;
        let entries = projected(&app, "");
        let folder = entries
            .iter()
            .find(|entry| {
                entry
                    .folder
                    .as_ref()
                    .is_some_and(|folder| folder.0 == "folder")
            })
            .expect("owned folder stays");
        assert_eq!(folder.folder.as_ref().unwrap().2, 1);
        assert_eq!(folder.depth, 0);
        assert!(!entries.iter().any(|entry| {
            entry
                .folder
                .as_ref()
                .is_some_and(|folder| folder.0 == "empty")
        }));
        // The collapsed folder keeps hiding its owned playlist; the other
        // owned playlist waits at the top level.
        assert!(
            !entries.iter().any(|entry| entry.uri == uri("c")),
            "collapsed folders stay collapsed"
        );
        let top = entries
            .iter()
            .find(|entry| entry.uri == uri("a"))
            .expect("owned top-level playlist stays");
        assert_eq!(top.depth, 0);
        assert!(entries.iter().any(|entry| entry.liked));
        // Expanding reveals the owned playlist inside its folder.
        app.collapsed_folders.clear();
        let expanded = projected(&app, "");
        let inside = expanded
            .iter()
            .find(|entry| entry.uri == uri("c"))
            .expect("owned playlist in its folder");
        assert_eq!(inside.depth, 1);
        app.collapsed_folders = vec!["folder".into()];
        app.settings.library_by_you = false;
        let restored = projected(&app, "");
        assert!(restored.iter().any(|entry| {
            entry
                .folder
                .as_ref()
                .is_some_and(|folder| folder.0 == "empty")
        }));
        assert_eq!(app.collapsed_folders, ["folder"]);
        app.backend.shutdown();
    }

    /// Verify the owned Spotify order keeps folders, uses the first duplicate
    /// rootlist entry, keeps unlisted playlists visible, and applies pins
    /// without rewriting data.
    #[test]
    fn by_you_spotify_order_keeps_folders_first_occurrences_missing_rows_and_pins() {
        use crate::player::RootlistEntry;
        let mut app = ownership_app("by-you-rootlist-index");
        let owner = app.user_id().unwrap().to_string();
        app.library.playlists.get_mut().unwrap()[3].owner.id = Some(owner);
        app.settings.library_by_you = true;
        app.settings.liked_songs_pinned = false;
        app.settings
            .library_sort
            .insert(Filter::Playlists, LibrarySort::Spotify);
        app.rootlist = vec![
            RootlistEntry::FolderStart {
                id: "folder".into(),
                name: "Folder".into(),
            },
            RootlistEntry::Playlist(uri("c")),
            RootlistEntry::Playlist(uri("b")),
            RootlistEntry::FolderEnd,
            RootlistEntry::Playlist(uri("a")),
            RootlistEntry::Playlist(uri("c")),
        ];
        let rootlist = app.rootlist.clone();
        let entries = projected(&app, "");
        let folder = entries
            .iter()
            .find(|entry| entry.folder.is_some())
            .expect("folder stays with the filter on");
        assert_eq!(folder.folder.as_ref().unwrap().2, 1);
        assert_eq!(folder.depth, 0);
        assert_eq!(
            entries
                .iter()
                .find(|entry| entry.uri == uri("c"))
                .expect("owned playlist stays in its folder")
                .depth,
            1
        );
        assert!(!entries.iter().any(|entry| entry.uri == uri("b")));
        assert_eq!(ids(&entries), ["", "c", "a", "d", ""]);
        app.settings.pinned_contexts = vec![uri("a")];
        assert_eq!(ids(&projected(&app, "")), ["a", "", "c", "d", ""]);
        assert_eq!(app.rootlist, rootlist);
        assert_eq!(
            app.library
                .playlists
                .get()
                .unwrap()
                .iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            ["a", "b", "c", "d"]
        );
        app.backend.shutdown();
    }

    /// Check that pre-filter settings load with By You disabled and an enabled
    /// preference survives serialization without requiring a settings migration.
    #[test]
    fn by_you_defaults_off_in_older_settings_and_round_trips() {
        let mut settings: Settings = serde_json::from_str("{}").unwrap();
        assert!(!settings.library_by_you);
        settings.library_by_you = true;
        let restored: Settings =
            serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        assert!(restored.library_by_you);
    }

    #[test]
    fn warm_projection_tracks_mutations_without_caching_display_data() {
        use std::sync::Arc;
        let mut app = ownership_app("projection-refresh");
        let ctx = egui::Context::default();
        let list = |app: &App| {
            projected_rows(
                app,
                &ctx,
                Filter::Playlists,
                LibrarySort::RecentlyPlayed,
                "",
            )
        };
        let first = list(&app);
        let first_view = view(&app, &first.rows);
        assert_eq!(ids(&first_view), ["", "d", "a", "b", "c"]);
        assert_eq!(first.pinned_rows, 1);
        // No source-length or generation change: the displayed labels,
        // ownership, permission and art still update immediately.
        let mine = app.user_id().unwrap().to_owned();
        let playlist = &mut app.library.playlists.get_mut().unwrap()[3];
        playlist.name = "Now renamed".into();
        playlist.owner.id = Some(mine);
        playlist.images.push(crate::api::models::Image {
            url: "fresh".into(),
            ..Default::default()
        });
        app.library.liked.total = Some(7);
        let warm = list(&app);
        assert!(Arc::ptr_eq(&first, &warm));
        let row = warm.rows[1].entry(&app);
        assert_eq!(row.name, "Now renamed");
        assert!(row.editable && row.owned && warm.rows[1].accepts_drop(&app));
        assert_eq!(row.image.as_deref(), Some("fresh"));
        assert_eq!(
            warm.rows[0].entry(&app).subtitle,
            app.locale.liked_song_count(7)
        );
        app.recent_contexts.reverse();
        assert_eq!(ids(&view(&app, &list(&app).rows)), ["", "a", "d", "b", "c"]);
        app.settings.pinned_contexts = vec![uri("b")];
        assert_eq!(list(&app).pinned_rows, 2);
        assert_eq!(ids(&view(&app, &list(&app).rows)), ["", "b", "a", "d", "c"]);
        app.settings.library_by_you = true;
        assert_eq!(ids(&view(&app, &list(&app).rows)), ["", "a", "d", "c"]);
        app.user.as_mut().unwrap().id = "someone-else".into();
        assert_eq!(ids(&view(&app, &list(&app).rows)), ["", "b"]);
        app.library.playlists = Loadable::Loading;
        assert_eq!(list(&app).rows, [Row::Liked]);
        app.backend.shutdown();
    }

    #[test]
    fn projection_invalidates_for_tree_search_and_order_changes() {
        use crate::player::RootlistEntry::{FolderEnd, FolderStart, Playlist};
        let mut app = app("projection-folders");
        app.rootlist = vec![
            FolderStart {
                id: "f".into(),
                name: "First".into(),
            },
            Playlist(uri("a")),
            FolderStart {
                id: "g".into(),
                name: "Second".into(),
            },
            Playlist(uri("c")),
            FolderEnd,
            FolderEnd,
            Playlist(uri("d")),
        ];
        let ctx = egui::Context::default();
        let check = |app: &App, needle: &str| {
            let sort = selected_sort(app, Filter::Playlists);
            let cached = projected_rows(app, &ctx, Filter::Playlists, sort, needle);
            let actual = view(app, &cached.rows);
            let expected = projected(app, needle);
            assert_eq!(ids(&actual), ids(&expected));
            assert_eq!(actual.len(), expected.len());
            for (a, b) in actual.iter().zip(&expected) {
                assert_eq!((&a.folder, &a.name, a.depth), (&b.folder, &b.name, b.depth));
            }
            actual
        };
        let initial = check(&app, "");
        assert_eq!(initial[1].folder.as_ref().unwrap().2, 2);
        assert_eq!(initial[3].folder.as_ref().unwrap().2, 1);
        app.collapsed_folders.push("g".into());
        assert!(!ids(&check(&app, "")).contains(&"c"));
        app.rootlist.swap(1, 3);
        assert!(!ids(&check(&app, "")).contains(&"a"));
        assert_eq!(ids(&check(&app, "zebra")), ["a"]);
        app.library.playlists.get_mut().unwrap()[0].name = "Renamed".into();
        assert!(check(&app, "zebra").is_empty());
        app.settings
            .library_sort
            .insert(Filter::Playlists, LibrarySort::Name);
        check(&app, "");
        app.settings
            .library_sort
            .insert(Filter::Playlists, LibrarySort::Local);
        app.settings.sidebar_order = vec![uri("a"), uri("d")];
        check(&app, "");
        app.settings.sidebar_order.reverse();
        check(&app, "");
        app.backend.shutdown();
    }

    #[test]
    fn empty_folders_reappear_after_loading_and_deep_closed_folders_stay_closed() {
        use crate::player::RootlistEntry::{FolderEnd, FolderStart, Playlist};
        let mut app = app("projection-loading");
        app.rootlist = (0..300)
            .map(|i| FolderStart {
                id: i.to_string(),
                name: format!("Folder {i}"),
            })
            .collect();
        app.rootlist.push(Playlist(uri("a")));
        app.rootlist.extend((0..300).map(|_| FolderEnd));
        app.rootlist.push(Playlist(uri("d")));
        app.collapsed_folders = vec!["0".into()];
        let ctx = egui::Context::default();
        let list =
            |app: &App| projected_rows(app, &ctx, Filter::Playlists, LibrarySort::Spotify, "");
        let visible = view(&app, &list(&app).rows);
        assert_eq!(ids(&visible), ["", "", "d", "b", "c"]);
        assert_eq!(visible[1].folder.as_ref().unwrap().2, 1);
        assert_eq!(visible[2].depth, 0);
        app.library.playlists = Loadable::Loading;
        assert_eq!(list(&app).rows, [Row::Liked]);
        app.library.playlists = Loadable::Loaded(Vec::new());
        assert_eq!(list(&app).rows.len(), 2);
        app.library.playlists = Loadable::Loading;
        assert_eq!(list(&app).rows, [Row::Liked]);
        app.backend.shutdown();
    }

    #[test]
    fn projections_track_same_size_edits_to_saved_shelves() {
        let mut app = app("projection-shelves");
        let ctx = egui::Context::default();
        let list =
            |app: &App, filter, sort, needle: &str| projected_rows(app, &ctx, filter, sort, needle);
        let album_search =
            |app: &App| list(app, Filter::Albums, LibrarySort::Library, "test-artist");
        assert!(album_search(&app).rows.is_empty());
        app.library.albums.items[0].album.artists[0].name = "Test-Artist".into();
        assert_eq!(album_search(&app).rows, [Row::Album(0)]);
        let artists = |app: &App| list(app, Filter::Artists, LibrarySort::Name, "");
        assert!(!artists(&app).rows.is_empty());
        app.library.artists.items[1].name = "000".into();
        assert_eq!(artists(&app).rows[0], Row::Artist(1));
        let podcasts = |app: &App| list(app, Filter::Podcasts, LibrarySort::RecentlyAdded, "");
        assert!(!podcasts(&app).rows.is_empty());
        app.library.shows.items[0].added_at = Some("2099-01-01T01:01:01Z".into());
        assert_eq!(podcasts(&app).rows[0], Row::Podcast(0));
        app.audiobook_shows
            .insert(app.library.shows.items[0].show.uri.clone());
        assert!(!podcasts(&app).rows.contains(&Row::Podcast(0)));
        app.backend.shutdown();
    }

    #[test]
    fn grid_cards_use_smaller_art_than_page_headers() {
        let images = [64, 300, 640]
            .map(|width| crate::api::models::Image {
                url: width.to_string(),
                width: Some(width),
                height: Some(width),
            })
            .to_vec();
        let playlist = Playlist {
            images: images.clone(),
            ..Default::default()
        };
        let entry = playlist_entry(Locale::English, &playlist, 0, "", false, 0, TEST_ART);
        assert_eq!(entry.image.as_deref(), Some("64"));
        assert_eq!(entry.grid_image.as_deref(), Some("300"));
        assert_eq!(pick_image(&images, 640), Some("640"));
    }

    #[test]
    fn library_grid_adds_columns_as_the_sidebar_grows() {
        let narrow = grid_layout(230.0);
        let medium = grid_layout(360.0);
        let wide = grid_layout(500.0);
        assert_eq!(narrow.columns, 2);
        assert_eq!(medium.columns, 3);
        assert_eq!(wide.columns, 4);
        for (width, layout) in [(230.0, narrow), (360.0, medium), (500.0, wide)] {
            let filled = layout.card_width * layout.columns as f32;
            assert!((filled - width).abs() < f32::EPSILON);
        }
    }

    #[test]
    fn grid_pin_and_play_controls_keep_opposite_corners() {
        let cover = Rect::from_min_size(pos2(10.0, 20.0), Vec2::splat(GRID_MIN_CARD_WIDTH));
        let pin = grid_pin_rect(cover);
        let play = grid_play_rect(cover);
        assert!(pin.center().x < cover.center().x && pin.center().y < cover.center().y);
        assert!(play.center().x > cover.center().x && play.center().y > cover.center().y);
        assert!(!pin.intersects(play));
    }

    #[test]
    fn grid_drop_positions_follow_visual_row_order() {
        let layout = grid_layout(360.0);
        let origin = pos2(20.0, 40.0);
        assert_eq!(grid_reorder_slot(pos2(21.0, 41.0), origin, layout, 8), 0);
        assert_eq!(
            grid_reorder_slot(
                pos2(origin.x + layout.card_width, origin.y + 1.0),
                origin,
                layout,
                8,
            ),
            1
        );
        assert_eq!(
            grid_reorder_slot(
                pos2(origin.x + 1.0, origin.y + layout.row_height + 1.0),
                origin,
                layout,
                8,
            ),
            3
        );
    }

    #[test]
    fn name_and_recent_sorts_keep_pins_and_do_not_rewrite_library_data() {
        let mut app = app("sorts");
        let mut entries = rows(&app);
        order_entries(
            &app,
            Filter::Playlists,
            LibrarySort::RecentlyPlayed,
            &mut entries,
        );
        assert_eq!(ids(&view(&app, &entries)), ["d", "a", "b", "c"]);
        order_entries(&app, Filter::Playlists, LibrarySort::Name, &mut entries);
        assert_eq!(ids(&view(&app, &entries)), ["b", "c", "d", "a"]);
        app.settings.pinned_contexts = vec![uri("a")];
        order_entries(&app, Filter::Playlists, LibrarySort::Name, &mut entries);
        assert_eq!(ids(&view(&app, &entries)), ["a", "b", "c", "d"]);
        assert_eq!(ids(&view(&app, &rows(&app))), ["a", "b", "c", "d"]);
        app.backend.shutdown();
    }

    /// Duplicate saved keys keep their first rank, while rows absent from
    /// the saved order keep their relative positions without changing source data.
    #[test]
    fn ranked_sorts_keep_first_duplicate_and_stable_order_for_missing_entries() {
        use crate::player::RootlistEntry;

        let mut app = app("ranked-sorts");
        app.settings.liked_songs_pinned = false;
        app.settings.pinned_contexts.clear();
        app.recent_contexts = ["c", "a", "c"].map(uri).to_vec();
        app.settings.sidebar_order = ["c", "a", "c"].map(uri).to_vec();
        app.rootlist = ["c", "a", "c"]
            .map(|id| RootlistEntry::Playlist(uri(id)))
            .to_vec();

        for (sort, expected) in [
            (LibrarySort::RecentlyPlayed, ["c", "a", "b", "d"]),
            (LibrarySort::Local, ["b", "d", "c", "a"]),
            (LibrarySort::Spotify, ["c", "a", "b", "d"]),
        ] {
            let mut entries = rows(&app);
            order_entries(&app, Filter::Playlists, sort, &mut entries);
            assert_eq!(ids(&view(&app, &entries)), expected, "{sort:?}");
        }

        app.settings.pinned_contexts = ["c", "a", "c"].map(uri).to_vec();
        let mut entries = rows(&app);
        order_entries(&app, Filter::Playlists, LibrarySort::Library, &mut entries);
        assert_eq!(ids(&view(&app, &entries)), ["c", "a", "b", "d"]);
        assert_eq!(ids(&view(&app, &rows(&app))), ["a", "b", "c", "d"]);
        app.backend.shutdown();
    }

    #[test]
    fn switching_sort_and_filtered_drag_preserve_the_full_local_arrangement() {
        let mut app = app("saved");
        app.settings.sidebar_order = ["c", "a", "b", "d"].map(uri).to_vec();
        let saved = app.settings.sidebar_order.clone();
        assert_eq!(selected_sort(&app, Filter::Playlists), LibrarySort::Local);
        app.settings
            .library_sort
            .insert(Filter::Playlists, LibrarySort::Name);
        assert_eq!(full_playlist_order(&app), ["b", "c", "d", "a"].map(uri));
        assert_eq!(app.settings.sidebar_order, saved);
        app.rootlist = vec![crate::player::RootlistEntry::Playlist(uri("d"))];
        app.settings
            .library_sort
            .insert(Filter::Playlists, LibrarySort::Local);
        assert_eq!(
            full_playlist_order(&app),
            saved,
            "a late rootlist cannot replace the chosen local order"
        );
        app.settings
            .library_sort
            .insert(Filter::Playlists, LibrarySort::Name);
        let filtered: Vec<_> = rows(&app)
            .into_iter()
            .filter(|row| row.uri(&app) == uri("c") || row.uri(&app) == uri("a"))
            .rev()
            .collect();
        drop_playlist_row(&mut app, &filtered, 0, 0, &uri("a"));
        apply_actions(&mut app);
        assert_eq!(app.settings.sidebar_order, ["b", "a", "c", "d"].map(uri));
        assert_eq!(selected_sort(&app, Filter::Playlists), LibrarySort::Local);
        app.settings
            .library_sort
            .insert(Filter::Playlists, LibrarySort::Name);
        drop_playlist_row(&mut app, &filtered, 0, 0, &uri("a"));
        apply_actions(&mut app);
        assert_eq!(app.settings.sidebar_order, ["b", "a", "c", "d"].map(uri));
        assert_eq!(
            selected_sort(&app, Filter::Playlists),
            LibrarySort::Local,
            "recreating a saved arrangement still leaves the automatic sort"
        );
        app.backend.shutdown();
    }

    #[test]
    fn spotify_order_keeps_nested_folders_and_pins_visible_when_collapsed() {
        use crate::player::RootlistEntry::{FolderEnd, FolderStart, Playlist};
        let mut app = app("folders");
        app.rootlist = vec![
            FolderStart {
                id: "outer".into(),
                name: "Outer".into(),
            },
            Playlist(uri("a")),
            FolderStart {
                id: "inner".into(),
                name: "Inner".into(),
            },
            Playlist(uri("b")),
            Playlist(uri("c")),
            FolderEnd,
            FolderEnd,
            Playlist(uri("d")),
            Playlist(uri("b")),
        ];
        app.collapsed_folders = vec!["inner".into()];
        app.settings.pinned_contexts = vec![uri("b")];
        let mut entries = vec![];
        folder_rows(&app, &mut entries);
        order_entries(&app, Filter::Playlists, LibrarySort::Spotify, &mut entries);
        assert_eq!(
            view(&app, &entries)
                .iter()
                .map(|row| (row.name.as_str(), row.depth))
                .collect::<Vec<_>>(),
            [
                ("Alpha", 0),
                ("Outer", 0),
                ("Zebra", 1),
                ("Inner", 1),
                ("Beta", 0)
            ]
        );
        app.collapsed_folders.clear();
        let mut entries = vec![];
        folder_rows(&app, &mut entries);
        order_entries(&app, Filter::Playlists, LibrarySort::Spotify, &mut entries);
        assert_eq!(
            view(&app, &entries)
                .iter()
                .map(|row| (row.name.as_str(), row.depth))
                .collect::<Vec<_>>(),
            [
                ("Alpha", 0),
                ("Outer", 0),
                ("Zebra", 1),
                ("Inner", 1),
                ("alpha", 2),
                ("Beta", 0)
            ]
        );
        app.backend.shutdown();
    }

    /// Name keeps playlists in their folders, as Spotify does: each folder's
    /// rows follow it in name order, folders sort among their siblings by
    /// name, and a pin still comes out of its folder to the top (#651).
    #[test]
    fn name_order_sorts_within_each_folder() {
        use crate::player::RootlistEntry::{FolderEnd, FolderStart, Playlist};
        let mut app = app("name-folders");
        app.settings.liked_songs_pinned = false;
        app.settings.pinned_contexts.clear();
        app.settings
            .library_sort
            .insert(Filter::Playlists, LibrarySort::Name);
        app.rootlist = vec![
            FolderStart {
                id: "outer".into(),
                name: "Outer".into(),
            },
            Playlist(uri("a")),
            FolderStart {
                id: "inner".into(),
                name: "Inner".into(),
            },
            Playlist(uri("c")),
            Playlist(uri("b")),
            FolderEnd,
            FolderEnd,
            Playlist(uri("d")),
        ];
        let rows = |app: &App| {
            projected(app, "")
                .iter()
                .map(|row| (row.name.clone(), row.depth))
                .collect::<Vec<_>>()
        };
        let expected = |rows: &[(&str, u8)]| {
            rows.iter()
                .map(|(name, depth)| (name.to_string(), *depth))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            rows(&app),
            expected(&[
                ("Beta", 0),
                ("Liked Songs", 0),
                ("Outer", 0),
                ("Inner", 1),
                ("Alpha", 2),
                ("alpha", 2),
                ("Zebra", 1),
            ])
        );
        app.settings.pinned_contexts = vec![uri("b")];
        assert_eq!(
            rows(&app),
            expected(&[
                ("Alpha", 0),
                ("Beta", 0),
                ("Liked Songs", 0),
                ("Outer", 0),
                ("Inner", 1),
                ("alpha", 2),
                ("Zebra", 1),
            ])
        );
        // A search still lists matching playlists flat.
        assert!(projected(&app, "a").iter().all(|row| row.depth == 0));
        app.backend.shutdown();
    }

    #[test]
    fn permute_places_each_entry_at_its_rank() {
        let mut items = ['a', 'b', 'c', 'd', 'e'];
        permute(&mut items, &[3, 0, 4, 1, 2]);
        assert_eq!(items, ['d', 'a', 'e', 'b', 'c']);
    }

    #[test]
    fn dragging_before_a_collapsed_folder_and_unpinning_keep_the_drop_position() {
        use crate::player::RootlistEntry::{FolderEnd, FolderStart, Playlist};
        let mut app = app("folder-drop");
        app.rootlist = vec![
            FolderStart {
                id: "folder".into(),
                name: "Folder".into(),
            },
            Playlist(uri("b")),
            Playlist(uri("c")),
            FolderEnd,
            Playlist(uri("d")),
            Playlist(uri("a")),
        ];
        app.collapsed_folders = vec!["folder".into()];
        let mut entries = vec![];
        folder_rows(&app, &mut entries);
        order_entries(&app, Filter::Playlists, LibrarySort::Spotify, &mut entries);
        drop_playlist_row(&mut app, &entries, 0, 0, &uri("a"));
        apply_actions(&mut app);
        assert_eq!(app.settings.sidebar_order, ["a", "b", "c", "d"].map(uri));
        app.settings.sidebar_order.clear();
        app.settings
            .library_sort
            .insert(Filter::Playlists, LibrarySort::Name);
        app.settings.pinned_contexts = vec![uri("a")];
        let mut entries = rows(&app);
        order_entries(&app, Filter::Playlists, LibrarySort::Name, &mut entries);
        drop_playlist_row(&mut app, &entries, 1, 2, &uri("a"));
        apply_actions(&mut app);
        assert_eq!(app.settings.library_pins(), [LIKED_SONGS_KEY]);
        assert_eq!(app.settings.sidebar_order, ["b", "a", "c", "d"].map(uri));
        app.backend.shutdown();
    }

    #[test]
    fn folder_names_and_subtitles_follow_the_locale() {
        use crate::i18n::Locale;
        use crate::player::RootlistEntry::{FolderEnd, FolderStart, Playlist};
        let mut app = app("folder-locale");
        app.locale = Locale::German;
        app.rootlist = vec![
            FolderStart {
                id: "folder".into(),
                name: String::new(),
            },
            Playlist(uri("a")),
            Playlist(uri("b")),
            FolderEnd,
        ];
        let mut entries = vec![];
        folder_rows(&app, &mut entries);
        let entries = view(&app, &entries);
        assert_eq!(entries[0].name, "Ordner");
        assert_eq!(entries[0].subtitle, "Ordner • 2 Playlists");
        assert_eq!(entries[0].grid_subtitle, "2 Playlists");
        app.backend.shutdown();
    }

    #[test]
    fn added_sort_uses_actual_instants_and_keeps_missing_dates_last() {
        let mut app = app("dates");
        app.library.albums.items = ["a", "b", "c", "d"]
            .map(|id| crate::api::models::SavedAlbum {
                album: crate::api::models::Album {
                    uri: uri(id),
                    ..Default::default()
                },
                ..Default::default()
            })
            .to_vec();
        let mut entries = (0..4).map(Row::Album).collect::<Vec<_>>();
        for (row, value) in app.library.albums.items.iter_mut().zip([
            Some("2026-09-09T09:00:00Z"),
            Some("2026-09-09T10:00:00+02:00"),
            None,
            Some("unknown"),
        ]) {
            row.added_at = value.map(str::to_owned);
        }
        entries.swap(0, 1);
        order_entries(
            &app,
            Filter::Albums,
            LibrarySort::RecentlyAdded,
            &mut entries,
        );
        assert_eq!(ids(&view(&app, &entries)), ["a", "b", "c", "d"]);
        assert!(!LibrarySort::RecentlyAdded.supports(Filter::Playlists));
        assert!(!LibrarySort::RecentlyAdded.supports(Filter::Artists));
        assert!(LibrarySort::RecentlyAdded.supports(Filter::Podcasts));
        app.backend.shutdown();
    }

    #[test]
    fn preferences_round_trip_and_new_playlists_still_precede_saved_order() {
        let mut app = app("migration");
        app.settings = serde_json::from_str(
            r#"{"sidebar_order":["spotify:playlist:c","spotify:playlist:a","spotify:playlist:b"]}"#,
        )
        .unwrap();
        assert_eq!(selected_sort(&app, Filter::Playlists), LibrarySort::Local);
        assert_eq!(selected_sort(&app, Filter::Albums), LibrarySort::Library);
        assert_eq!(full_playlist_order(&app), ["d", "c", "a", "b"].map(uri));
        app.settings
            .library_sort
            .insert(Filter::Playlists, LibrarySort::Spotify);
        app.settings
            .library_sort
            .insert(Filter::Albums, LibrarySort::RecentlyAdded);
        let restored: Settings =
            serde_json::from_str(&serde_json::to_string(&app.settings).unwrap()).unwrap();
        assert_eq!(restored, app.settings);
        app.backend.shutdown();
    }

    #[test]
    fn dropping_at_the_end_of_the_pin_block_keeps_the_item_pinned() {
        let mut app = app("pin-boundary");
        app.settings.pinned_contexts = [uri("d"), uri("a")].to_vec();
        let mut entries = rows(&app);
        entries.push(Row::Liked);
        order_entries(
            &app,
            Filter::Playlists,
            selected_sort(&app, Filter::Playlists),
            &mut entries,
        );

        drop_playlist_row(&mut app, &entries, 3, 3, LIKED_SONGS_KEY);
        apply_actions(&mut app);

        assert_eq!(
            app.settings.library_pins(),
            [uri("d"), uri("a"), LIKED_SONGS_KEY.into()]
        );
        app.backend.shutdown();
    }

    #[test]
    fn liked_songs_moves_among_pins_and_retains_its_local_position() {
        let mut app = app("liked-position");
        app.settings.pinned_contexts = [uri("d"), uri("a")].to_vec();
        let ordered = |app: &App| {
            let mut entries = rows(app);
            entries.push(Row::Liked);
            order_entries(
                app,
                Filter::Playlists,
                selected_sort(app, Filter::Playlists),
                &mut entries,
            );
            entries
        };
        let entries = ordered(&app);
        assert_eq!(entries[0].ordering_key(&app), LIKED_SONGS_KEY);
        drop_playlist_row(&mut app, &entries, 3, 2, LIKED_SONGS_KEY);
        assert_eq!(
            app.settings.library_pins()[0],
            LIKED_SONGS_KEY,
            "the view only emits an action"
        );
        apply_actions(&mut app);
        assert_eq!(
            app.settings.library_pins(),
            [uri("d"), LIKED_SONGS_KEY.into(), uri("a")]
        );
        assert!(app.settings.sidebar_order.is_empty());
        let entries = ordered(&app);
        drop_playlist_row(&mut app, &entries, 3, 4, LIKED_SONGS_KEY);
        apply_actions(&mut app);
        assert!(!app.settings.liked_songs_pinned);
        let saved = [uri("b"), LIKED_SONGS_KEY.into(), uri("c")];
        assert_eq!(full_playlist_order(&app), saved);
        app.settings
            .library_sort
            .insert(Filter::Playlists, LibrarySort::Name);
        assert_eq!(
            full_playlist_order(&app),
            [uri("b"), uri("c"), LIKED_SONGS_KEY.into()]
        );
        app.settings
            .library_sort
            .insert(Filter::Playlists, LibrarySort::Local);
        app.rootlist = vec![crate::player::RootlistEntry::Playlist(uri("c"))];
        app.user.as_mut().unwrap().id = "another-account".into();
        app.settings =
            serde_json::from_str(&serde_json::to_string(&app.settings).unwrap()).unwrap();
        assert_eq!(
            full_playlist_order(&app),
            saved,
            "restart and account/rootlist changes preserve the local placement"
        );
        let filtered: Vec<_> = ordered(&app)
            .into_iter()
            .filter(|entry| entry.uri(&app) == uri("c") || entry.uri(&app) == uri("b"))
            .collect();
        drop_playlist_row(&mut app, &filtered, 0, 0, &uri("c"));
        apply_actions(&mut app);
        assert_eq!(
            full_playlist_order(&app),
            [uri("c"), uri("b"), LIKED_SONGS_KEY.into()],
            "a hidden Liked Songs keeps its place in the full arrangement"
        );
        assert!(
            liked_entry(&app).uri.is_empty(),
            "the ordering key is never a Spotify URI"
        );
        app.backend.shutdown();
    }

    #[test]
    fn unpinned_liked_songs_follows_recent_play_and_spotify_order_without_entering_folders() {
        use crate::player::RootlistEntry::{FolderEnd, FolderStart, Playlist};
        let mut app = app("liked-sorts");
        app.settings.liked_songs_pinned = false;
        app.recent_contexts = vec![
            uri("a"),
            format!("spotify:user:{}:collection", app.user_id().unwrap()),
            uri("c"),
        ];
        app.settings
            .library_sort
            .insert(Filter::Playlists, LibrarySort::RecentlyPlayed);
        assert_eq!(
            full_playlist_order(&app),
            [
                uri("a"),
                LIKED_SONGS_KEY.into(),
                uri("c"),
                uri("b"),
                uri("d")
            ]
        );
        app.rootlist = vec![
            FolderStart {
                id: "folder".into(),
                name: "Folder".into(),
            },
            Playlist(uri("c")),
            FolderEnd,
            Playlist(uri("a")),
        ];
        app.collapsed_folders = vec!["folder".into()];
        app.settings
            .library_sort
            .insert(Filter::Playlists, LibrarySort::Spotify);
        let mut entries = vec![Row::Liked];
        folder_rows(&app, &mut entries);
        order_entries(&app, Filter::Playlists, LibrarySort::Spotify, &mut entries);
        assert!(entries.last().unwrap().entry(&app).liked);
        assert_eq!(entries.last().unwrap().entry(&app).depth, 0);
        drop_playlist_row(&mut app, &entries, 0, 0, LIKED_SONGS_KEY);
        apply_actions(&mut app);
        assert_eq!(
            full_playlist_order(&app),
            [
                LIKED_SONGS_KEY.into(),
                uri("c"),
                uri("a"),
                uri("b"),
                uri("d")
            ]
        );
        let mut entries = rows(&app);
        entries.push(Row::Liked);
        let end = entries.len();
        drop_playlist_row(&mut app, &entries, 0, end, LIKED_SONGS_KEY);
        apply_actions(&mut app);
        assert_eq!(full_playlist_order(&app).last().unwrap(), LIKED_SONGS_KEY);
        app.backend.shutdown();
    }
}
