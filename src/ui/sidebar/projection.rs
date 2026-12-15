//! Virtualise the library's model as well as its paint. An offscreen row
//! needs a position in the order, not two covers, a page and three labels.
//! Keep only indices for the current shelf. A visible row always reads its
//! current artwork, title, permissions, counts and locale from the app.
use std::borrow::Cow;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use super::{
    App, Entry, EntryArt, Filter, LIKED_SONGS_KEY, LibrarySort, Page, gettext, liked_entry,
    pick_image, playlist_entry,
};
use crate::player::RootlistEntry;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Row {
    Liked,
    Playlist {
        index: usize,
        depth: u8,
    },
    Folder {
        index: usize,
        depth: u8,
        collapsed: bool,
        count: usize,
    },
    Album(usize),
    Artist(usize),
    Podcast(usize),
}

impl Row {
    pub(super) fn playlist(index: usize) -> Self {
        Self::Playlist { index, depth: 0 }
    }

    pub(super) fn uri(self, app: &App) -> &str {
        match self {
            Self::Playlist { index, .. } => &app.library.playlists.get().unwrap()[index].uri,
            Self::Album(index) => &app.library.albums.items[index].album.uri,
            Self::Artist(index) => &app.library.artists.items[index].uri,
            Self::Podcast(index) => &app.library.shows.items[index].show.uri,
            Self::Liked | Self::Folder { .. } => "",
        }
    }

    pub(super) fn ordering_key(self, app: &App) -> &str {
        if self == Self::Liked {
            LIKED_SONGS_KEY
        } else {
            self.uri(app)
        }
    }

    fn name(self, app: &App) -> Cow<'_, str> {
        match self {
            Self::Liked => gettext(app.locale, "Liked Songs"),
            Self::Folder { index, .. } => {
                let RootlistEntry::FolderStart { name, .. } = &app.rootlist[index] else {
                    unreachable!("folder row points to its opening marker")
                };
                if name.is_empty() {
                    gettext(app.locale, "Folder")
                } else {
                    Cow::Borrowed(name)
                }
            }
            Self::Playlist { index, .. } => {
                Cow::Borrowed(&app.library.playlists.get().unwrap()[index].name)
            }
            Self::Album(index) => Cow::Borrowed(&app.library.albums.items[index].album.name),
            Self::Artist(index) => Cow::Borrowed(&app.library.artists.items[index].name),
            Self::Podcast(index) => Cow::Borrowed(&app.library.shows.items[index].show.name),
        }
    }

    pub(super) fn folder_id(self, app: &App) -> Option<&str> {
        if let Self::Folder { index, .. } = self
            && let RootlistEntry::FolderStart { id, .. } = &app.rootlist[index]
        {
            Some(id)
        } else {
            None
        }
    }

    fn depth(self) -> u8 {
        match self {
            Self::Folder { depth, .. } | Self::Playlist { depth, .. } => depth,
            _ => 0,
        }
    }

    pub(super) fn accepts_drop(self, app: &App) -> bool {
        match self {
            Self::Liked => true,
            Self::Playlist { index, .. } => {
                app.can_edit_playlist(&app.library.playlists.get().unwrap()[index])
            }
            _ => false,
        }
    }

    pub(super) fn entry(self, app: &App) -> Entry {
        let locale = app.locale;
        let art = EntryArt::of(app);
        match self {
            Self::Liked => liked_entry(app),
            Self::Playlist { index, depth } => {
                let playlist = &app.library.playlists.get().unwrap()[index];
                playlist_entry(
                    locale,
                    playlist,
                    index,
                    app.user_id().unwrap_or(""),
                    app.can_edit_playlist(playlist),
                    depth,
                    art,
                )
            }
            Self::Folder {
                depth,
                collapsed,
                count,
                ..
            } => Entry {
                name: self.name(app).into_owned(),
                subtitle: locale.folder_playlist_count(count as u32),
                grid_subtitle: locale.playlist_count(count as u32),
                page: Page::Home,
                folder: Some((self.folder_id(app).unwrap().to_owned(), collapsed, count)),
                depth,
                ..Entry::plain()
            },
            Self::Album(index) => {
                let album = &app.library.albums.items[index].album;
                let artists = crate::api::models::join_names(
                    album.artists.iter().map(|artist| artist.name.as_str()),
                );
                Entry {
                    image: pick_image(&album.images, art.row).map(str::to_string),
                    grid_image: pick_image(&album.images, art.grid).map(str::to_string),
                    name: album.name.clone(),
                    subtitle: format!("{} • {artists}", app.album_kind_label(album)),
                    grid_subtitle: artists,
                    page: Page::Album(album.id.clone()),
                    uri: album.uri.clone(),
                    ..Entry::plain()
                }
            }
            Self::Artist(index) => {
                let artist = &app.library.artists.items[index];
                Entry {
                    image: pick_image(&artist.images, art.row).map(str::to_string),
                    grid_image: pick_image(&artist.images, art.grid).map(str::to_string),
                    name: artist.name.clone(),
                    subtitle: gettext(locale, "Artist").into_owned(),
                    page: Page::Artist(artist.id.clone()),
                    uri: artist.uri.clone(),
                    round: true,
                    ..Entry::plain()
                }
            }
            Self::Podcast(index) => {
                let show = &app.library.shows.items[index].show;
                Entry {
                    image: pick_image(&show.images, art.row).map(str::to_string),
                    grid_image: pick_image(&show.images, art.grid).map(str::to_string),
                    name: show.name.clone(),
                    // Translators: {publisher} is the podcast's publisher.
                    subtitle: gettext(locale, "Podcast • {publisher}")
                        .replace("{publisher}", &show.publisher),
                    grid_subtitle: show.publisher.clone(),
                    page: Page::Show(show.id.clone()),
                    uri: show.uri.clone(),
                    ..Entry::plain()
                }
            }
        }
    }
}

// A generation or length alone misses in-place renames, reordered lists,
// ownership changes, books classified after loading and new history. Scan
// only data that can change membership or order. Never cache an Entry:
// changes to display-only data need no invalidation.
#[derive(PartialEq, Eq)]
struct ProjectionKey {
    filter: Filter,
    sort: LibrarySort,
    count: usize,
    root_count: usize,
    fingerprint: u64,
}

fn projection_key(app: &App, filter: Filter, sort: LibrarySort, needle: &str) -> ProjectionKey {
    let mut hash = DefaultHasher::new();
    let names = !needle.is_empty() || sort == LibrarySort::Name;
    needle.hash(&mut hash);
    app.settings.pinned_contexts.hash(&mut hash);
    app.settings.liked_songs_pinned.hash(&mut hash);
    if sort == LibrarySort::RecentlyPlayed {
        app.recent_contexts.hash(&mut hash);
    }
    let mut root_count = 0;
    // With no pins or search, these two shelves are simply all the
    // positions in order. A same-size replacement cannot change that.
    let natural = sort == LibrarySort::Library
        && needle.is_empty()
        && app.settings.pinned_contexts.is_empty();
    let count = match filter {
        Filter::Albums if natural => app.library.albums.items.len(),
        Filter::Artists if natural => app.library.artists.items.len(),
        Filter::Playlists => {
            (app.locale as usize).hash(&mut hash);
            app.user_id().hash(&mut hash);
            app.settings.library_by_you.hash(&mut hash);
            if sort == LibrarySort::Local {
                app.settings.sidebar_order.hash(&mut hash);
            }
            if matches!(sort, LibrarySort::Spotify | LibrarySort::Name) {
                root_count = app.rootlist.len();
                app.collapsed_folders.hash(&mut hash);
                for item in &app.rootlist {
                    std::mem::discriminant(item).hash(&mut hash);
                    match item {
                        RootlistEntry::Playlist(uri) => uri.hash(&mut hash),
                        RootlistEntry::FolderStart { id, name } => {
                            id.hash(&mut hash);
                            if names {
                                name.hash(&mut hash);
                            }
                        }
                        RootlistEntry::FolderEnd => {}
                    }
                }
            }
            let loaded = app.library.playlists.get();
            // A loaded, empty library can still contain empty folders.
            // While the list is loading, only Liked Songs is shown.
            loaded.is_some().hash(&mut hash);
            let list = loaded.map(Vec::as_slice).unwrap_or_default();
            for playlist in list {
                playlist.uri.hash(&mut hash);
                if names {
                    playlist.name.hash(&mut hash);
                }
                if app.settings.library_by_you {
                    playlist.owner.id.hash(&mut hash);
                }
            }
            list.len()
        }
        Filter::Albums => {
            for saved in &app.library.albums.items {
                saved.album.uri.hash(&mut hash);
                if names {
                    saved.album.name.hash(&mut hash);
                }
                if !needle.is_empty() {
                    saved.album.artists.len().hash(&mut hash);
                    for artist in &saved.album.artists {
                        artist.name.hash(&mut hash);
                    }
                }
                if sort == LibrarySort::RecentlyAdded {
                    saved.added_at.hash(&mut hash);
                }
            }
            app.library.albums.items.len()
        }
        Filter::Artists => {
            for artist in &app.library.artists.items {
                artist.uri.hash(&mut hash);
                if names {
                    artist.name.hash(&mut hash);
                }
            }
            app.library.artists.items.len()
        }
        Filter::Podcasts => {
            for saved in &app.library.shows.items {
                saved.show.uri.hash(&mut hash);
                app.audiobook_shows
                    .contains(&saved.show.uri)
                    .hash(&mut hash);
                if names {
                    saved.show.name.hash(&mut hash);
                }
                if sort == LibrarySort::RecentlyAdded {
                    saved.added_at.hash(&mut hash);
                }
            }
            app.library.shows.items.len()
        }
    };
    ProjectionKey {
        filter,
        sort,
        count,
        root_count,
        fingerprint: hash.finish(),
    }
}

pub(super) struct Projection {
    key: ProjectionKey,
    pub(super) rows: Vec<Row>,
    pub(super) pinned_rows: usize,
}

pub(super) fn projected_rows(
    app: &App,
    ctx: &egui::Context,
    filter: Filter,
    sort: LibrarySort,
    needle: &str,
) -> Arc<Projection> {
    let id = egui::Id::unique("sidebar-row-projection");
    let key = projection_key(app, filter, sort, needle);
    if let Some(cached) = ctx.data(|data| data.get_temp::<Arc<Projection>>(id))
        && cached.key == key
    {
        return cached;
    }
    let mut rows = Vec::with_capacity(if needle.is_empty() { key.count + 1 } else { 0 });
    match filter {
        Filter::Playlists => playlist_rows(app, sort, needle, &mut rows),
        Filter::Albums => {
            for (index, saved) in app.library.albums.items.iter().enumerate() {
                let album = &saved.album;
                if needle.is_empty()
                    || album.name.to_lowercase().contains(needle)
                    || album
                        .artists
                        .iter()
                        .any(|a| a.name.to_lowercase().contains(needle))
                {
                    rows.push(Row::Album(index));
                }
            }
        }
        Filter::Artists => {
            for (index, artist) in app.library.artists.items.iter().enumerate() {
                if needle.is_empty() || artist.name.to_lowercase().contains(needle) {
                    rows.push(Row::Artist(index));
                }
            }
        }
        Filter::Podcasts => {
            for (index, saved) in app.library.shows.items.iter().enumerate() {
                if !app.audiobook_shows.contains(&saved.show.uri)
                    && (needle.is_empty() || saved.show.name.to_lowercase().contains(needle))
                {
                    rows.push(Row::Podcast(index));
                }
            }
        }
    }
    let pinned_rows = order_entries(app, filter, sort, &mut rows);
    let result = Arc::new(Projection {
        key,
        rows,
        pinned_rows,
    });
    ctx.data_mut(|data| data.insert_temp(id, Arc::clone(&result)));
    result
}

fn saved_time(value: Option<&str>) -> Option<i64> {
    value
        .and_then(|text| text.parse::<jiff::Timestamp>().ok())
        .map(|time| time.as_millisecond())
}

/// Build the ranks once per order change, keeping the first occurrence just as
/// `position` did. Searching the whole order from a sort comparator makes
/// scrolling a large library quadratic even when only visible rows are drawn.
fn first_ranks<'a>(
    keys: impl Iterator<Item = &'a str>,
) -> std::collections::HashMap<&'a str, usize> {
    let mut ranks = std::collections::HashMap::new();
    for (rank, key) in keys.enumerate() {
        ranks.entry(key).or_insert(rank);
    }
    ranks
}

/// Applies the selected library order, then places pins first in their saved
/// order. New playlists precede a saved local arrangement, and pinned playlists
/// are shown at the top level rather than inside their folders.
pub(super) fn order_entries(
    app: &App,
    shelf: Filter,
    sort: LibrarySort,
    entries: &mut [Row],
) -> usize {
    match sort {
        LibrarySort::Name => {
            // Sort paths, not flattened folder contents. Borrow each part
            // instead of copying every ancestor's strings into every path.
            let keys: Vec<_> = entries
                .iter()
                .map(|row| {
                    (
                        row.name(app).to_lowercase(),
                        row.folder_id(app).unwrap_or_else(|| row.uri(app)),
                    )
                })
                .collect();
            let mut order: Vec<usize> = (0..entries.len()).collect();
            if entries.iter().any(|row| matches!(row, Row::Folder { .. })) {
                let mut folders = Vec::new();
                let paths: Vec<_> = entries
                    .iter()
                    .zip(&keys)
                    .map(|(row, key)| {
                        folders.truncate(row.depth() as usize);
                        let mut path = Vec::with_capacity(folders.len() + 1);
                        path.extend_from_slice(&folders);
                        path.push(key);
                        if matches!(row, Row::Folder { .. }) {
                            folders.push(key);
                        }
                        path
                    })
                    .collect();
                order.sort_by(|a, b| paths[*a].cmp(&paths[*b]));
            } else {
                order.sort_by(|a, b| keys[*a].cmp(&keys[*b]));
            }
            permute(entries, &order);
        }
        LibrarySort::RecentlyPlayed => {
            let ranks = first_ranks(app.recent_contexts.iter().map(String::as_str));
            let liked_uri = app.user_id().map(crate::link::liked_songs_uri);
            entries.sort_by_cached_key(|row| {
                let key = if *row == Row::Liked {
                    liked_uri.as_deref()
                } else {
                    Some(row.uri(app))
                };
                key.and_then(|key| ranks.get(key))
                    .copied()
                    .unwrap_or(usize::MAX)
            });
        }
        // Parse at most once per row, and only in the date order.
        LibrarySort::RecentlyAdded => entries.sort_by_cached_key(|row| {
            let time = match *row {
                Row::Album(index) => {
                    saved_time(app.library.albums.items[index].added_at.as_deref())
                }
                Row::Podcast(index) => {
                    saved_time(app.library.shows.items[index].added_at.as_deref())
                }
                _ => None,
            };
            (time.is_none(), std::cmp::Reverse(time))
        }),
        LibrarySort::Local => {
            let ranks = first_ranks(app.settings.sidebar_order.iter().map(String::as_str));
            entries.sort_by_cached_key(|row| match ranks.get(row.ordering_key(app)) {
                Some(&rank) => (1, rank),
                None => (
                    0,
                    match row {
                        Row::Playlist { index, .. } => *index,
                        _ => 0,
                    },
                ),
            });
        }
        LibrarySort::Spotify if !entries.iter().any(|row| matches!(row, Row::Folder { .. })) => {
            let ranks = first_ranks(app.rootlist.iter().filter_map(|row| match row {
                RootlistEntry::Playlist(uri) => Some(uri.as_str()),
                _ => None,
            }));
            entries.sort_by_cached_key(|row| {
                (
                    *row == Row::Liked,
                    ranks.get(row.uri(app)).copied().unwrap_or(usize::MAX),
                )
            });
        }
        LibrarySort::Spotify => entries.sort_by_key(|row| *row == Row::Liked),
        LibrarySort::Library => {}
    }
    let pins = app.settings.library_pins();
    if pins.is_empty() {
        return 0;
    }
    let ranks = first_ranks(pins.iter().map(String::as_str));
    entries.sort_by_cached_key(|row| {
        ranks
            .get(row.ordering_key(app))
            .copied()
            .unwrap_or(usize::MAX)
    });
    let pinned = entries
        .iter()
        .take_while(|row| ranks.contains_key(row.ordering_key(app)))
        .count();
    if shelf == Filter::Playlists {
        for row in &mut entries[..pinned] {
            if let Row::Playlist { depth, .. } = row {
                *depth = 0;
            }
        }
    }
    pinned
}

/// Puts `entries[order[i]]` at position `i`.
pub(super) fn permute<T>(entries: &mut [T], order: &[usize]) {
    let mut place: Vec<usize> = vec![0; order.len()];
    for (to, &from) in order.iter().enumerate() {
        place[from] = to;
    }
    for start in 0..entries.len() {
        while place[start] != start {
            let to = place[start];
            entries.swap(start, to);
            place.swap(start, to);
        }
    }
}

/// Project the playlist shelf without changing its saved order or pins.
/// The Spotify order keeps the folder tree; text search stays flat so
/// matches in collapsed folders remain reachable.
pub(super) fn playlist_rows(app: &App, sort: LibrarySort, needle: &str, entries: &mut Vec<Row>) {
    if needle.is_empty() || Row::Liked.name(app).to_lowercase().contains(needle) {
        entries.push(Row::Liked);
    }
    let user_id = app.user_id().filter(|id| !id.is_empty());
    let folders = match sort {
        LibrarySort::Spotify => true,
        LibrarySort::Name => app
            .rootlist
            .iter()
            .any(|row| matches!(row, RootlistEntry::FolderStart { .. })),
        _ => false,
    };
    if folders && needle.is_empty() {
        folder_rows(app, entries);
    } else if let Some(playlists) = app.library.playlists.get() {
        for (index, playlist) in playlists.iter().enumerate() {
            if app.settings.library_by_you && !user_id.is_some_and(|id| playlist.owned_by(id)) {
                continue;
            }
            if !needle.is_empty() && !playlist.name.to_lowercase().contains(needle) {
                continue;
            }
            entries.push(Row::playlist(index));
        }
    }
}

/// Nested counts in one walk. Each opening marker remembers the total at
/// that point, so its closing marker also includes playlists in subfolders.
/// Like the original Spotify list, count occurrences even for duplicate URIs.
fn folder_counts(
    rootlist: &[RootlistEntry],
    visible: impl Fn(&str) -> bool,
) -> std::collections::HashMap<usize, usize> {
    let mut counts = std::collections::HashMap::new();
    let mut stack = Vec::new();
    let mut total = 0;
    for (index, item) in rootlist.iter().enumerate() {
        match item {
            RootlistEntry::FolderStart { .. } => stack.push((index, total)),
            RootlistEntry::FolderEnd => {
                if let Some((start, before)) = stack.pop() {
                    counts.insert(start, total - before);
                }
            }
            RootlistEntry::Playlist(uri) => {
                if !stack.is_empty() && visible(uri) {
                    total += 1;
                }
            }
        }
    }
    for (start, before) in stack {
        counts.insert(start, total - before);
    }
    counts
}

/// Playlist rows in account order, including collapsible folders (#95).
/// With the By You filter only owned playlists are shown; folders left
/// empty are hidden and their counts reflect the visible rows.
pub(super) fn folder_rows(app: &App, entries: &mut Vec<Row>) {
    let Some(playlists) = app.library.playlists.get() else {
        return;
    };
    let by_uri: std::collections::HashMap<&str, (usize, &crate::api::models::Playlist)> = playlists
        .iter()
        .enumerate()
        .map(|(index, playlist)| (playlist.uri.as_str(), (index, playlist)))
        .collect();
    let by_you = app.settings.library_by_you;
    let owner = app.user_id().filter(|id| !id.is_empty());
    let visible = |playlist: &crate::api::models::Playlist| {
        !by_you || owner.is_some_and(|id| playlist.owned_by(id))
    };
    let counts = folder_counts(&app.rootlist, |uri| {
        !by_you
            || by_uri
                .get(uri)
                .is_some_and(|(_, playlist)| visible(playlist))
    });
    let mut depth = 0usize;
    // Rows inside a rolled-up folder stay off the list; the stack knows
    // how deep the rolled-up one sits.
    let mut hidden_from = None;
    // Folders emptied by the ownership filter are skipped with their whole
    // subtree; the depth below remembers where the skipped folder started.
    let mut skipped_from = None;
    let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for (index, row) in app.rootlist.iter().enumerate() {
        match row {
            RootlistEntry::FolderStart { id, .. } => {
                if skipped_from.is_some() || hidden_from.is_some() {
                    depth += 1;
                    continue;
                }
                let count = counts[&index];
                if by_you && count == 0 {
                    skipped_from = Some(depth);
                    depth += 1;
                    continue;
                }
                let collapsed = app.collapsed_folders.contains(id);
                entries.push(Row::Folder {
                    index,
                    depth: u8::try_from(depth).unwrap_or(u8::MAX),
                    count,
                    collapsed,
                });
                if collapsed {
                    hidden_from = Some(depth);
                }
                depth += 1;
            }
            RootlistEntry::FolderEnd => {
                depth = depth.saturating_sub(1);
                if skipped_from == Some(depth) {
                    skipped_from = None;
                }
                if hidden_from == Some(depth) {
                    hidden_from = None;
                }
            }
            RootlistEntry::Playlist(uri) => {
                if skipped_from.is_some() {
                    continue;
                }
                let Some((index, playlist)) = by_uri.get(uri.as_str()) else {
                    continue;
                };
                if !visible(playlist) {
                    continue;
                }
                if !seen.insert(uri.as_str()) {
                    continue;
                }
                if hidden_from.is_some() && !app.settings.pinned_contexts.contains(uri) {
                    continue;
                }
                entries.push(Row::Playlist {
                    index: *index,
                    depth: u8::try_from(depth).unwrap_or(u8::MAX),
                });
            }
        }
    }
    // Playlists the rootlist has not met yet, the newly followed, wait at
    // the end rather than vanish.
    for (index, playlist) in playlists.iter().enumerate() {
        if !visible(playlist) {
            continue;
        }
        if !seen.contains(playlist.uri.as_str()) {
            entries.push(Row::playlist(index));
        }
    }
}
