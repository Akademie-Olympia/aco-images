//! The properties of a picture: file, camera, location and description. The
//! description fields can be changed; the location or all metadata can be
//! removed before a picture is shared. Metadata is read and written by the
//! helper process in `exif`, off the UI thread.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use aco_common::tr;
use adw::prelude::*;
use gtk::{gio, glib};

use crate::exif::{self, Info};

struct Properties {
    path: PathBuf,
    toasts: adw::ToastOverlay,
    camera: adw::PreferencesGroup,
    camera_rows: gtk::ListBox,
    location: adw::PreferencesGroup,
    place: adw::ActionRow,
    height: adw::ActionRow,
    description: adw::PreferencesGroup,
    entries: Vec<(&'static str, adw::EntryRow)>,
    save: gtk::Button,
    privacy: adw::PreferencesGroup,
    original: RefCell<Info>,
    changed: Box<dyn Fn()>,
}

fn property_row(title: &str, value: &str) -> adw::ActionRow {
    adw::ActionRow::builder()
        .title(title)
        .subtitle(glib::markup_escape_text(value).as_str())
        .subtitle_selectable(true)
        .css_classes(["property"])
        .build()
}

fn file_size(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1_048_576.0 {
        format!("{:.1} MB", b / 1_048_576.0)
    } else {
        format!("{:.0} KB", (b / 1024.0).max(1.0))
    }
}

/// "1/250 s", "2 s".
fn exposure(seconds: f64) -> String {
    if seconds > 0.0 && seconds < 1.0 {
        format!("1/{:.0} s", 1.0 / seconds)
    } else {
        format!("{seconds} s")
    }
}

/// "48.137200° N, 11.575400° E".
fn coordinates(lat: f64, lon: f64) -> String {
    format!(
        "{:.6}° {}, {:.6}° {}",
        lat.abs(),
        if lat < 0.0 { tr!("S") } else { tr!("N") },
        lon.abs(),
        if lon < 0.0 { tr!("W") } else { tr!("E") }
    )
}

/// Show the properties of `path`; `changed` runs after the file was changed.
pub fn show(parent: &impl IsA<gtk::Widget>, path: &Path, changed: impl Fn() + 'static) {
    let page = adw::PreferencesPage::new();

    // File: always known.
    let file = adw::PreferencesGroup::builder().title(tr!("File")).build();
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let folder = path.parent().map(|p| p.display().to_string()).unwrap_or_default();
    file.add(&property_row(&tr!("Name"), &name));
    file.add(&property_row(&tr!("Folder"), &folder));
    let meta = std::fs::metadata(path).ok();
    let mut size = meta.as_ref().map(|m| file_size(m.len())).unwrap_or_default();
    if let Some((format, w, h)) = gtk::gdk_pixbuf::Pixbuf::file_info(path) {
        size = tr!("{} · {} × {} pixels", size, w, h);
        let format = format.description().map(|d| d.to_string()).unwrap_or_else(|| format.name().map(|n| n.to_uppercase()).unwrap_or_default());
        file.add(&property_row(&tr!("Size"), &size));
        file.add(&property_row(&tr!("Format"), &format));
    } else {
        file.add(&property_row(&tr!("Size"), &size));
    }
    let modified = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|d| glib::DateTime::from_unix_local(d.as_secs() as i64).ok())
        .and_then(|d| d.format("%x %X").ok())
        .map(|s| s.to_string())
        .unwrap_or_default();
    file.add(&property_row(&tr!("Modified"), &modified));
    page.add(&file);

    // Camera and location appear once the metadata is read.
    let camera = adw::PreferencesGroup::builder().title(tr!("Camera")).visible(false).build();
    let camera_rows = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).build();
    camera.add(&camera_rows);
    page.add(&camera);

    let location = adw::PreferencesGroup::builder()
        .title(tr!("Location"))
        .description(tr!("Where the picture was taken. Remove it before sharing if it is private."))
        .visible(false)
        .build();
    let place = adw::ActionRow::builder()
        .title(tr!("Coordinates"))
        .css_classes(["property"])
        .subtitle_selectable(true)
        .build();
    let height = adw::ActionRow::builder().title(tr!("Altitude")).css_classes(["property"]).build();
    let copy = gtk::Button::builder()
        .icon_name("edit-copy-symbolic")
        .tooltip_text(tr!("Copy coordinates"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let map = gtk::Button::builder()
        .icon_name("mark-location-symbolic")
        .tooltip_text(tr!("Show on OpenStreetMap"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    place.add_suffix(&copy);
    place.add_suffix(&map);
    location.add(&place);
    location.add(&height);
    let remove_location = gtk::Button::builder()
        .label(tr!("Remove location"))
        .valign(gtk::Align::Center)
        .css_classes(["flat", "destructive-action"])
        .build();
    location.set_header_suffix(Some(&remove_location));
    page.add(&location);

    // Description: editable where the format can hold metadata.
    let description = adw::PreferencesGroup::builder().title(tr!("Description")).build();
    let save = gtk::Button::builder()
        .label(tr!("Save"))
        .valign(gtk::Align::Center)
        .sensitive(false)
        .css_classes(["suggested-action"])
        .build();
    description.set_header_suffix(Some(&save));
    let labels = [tr!("Description"), tr!("Artist"), tr!("Copyright"), tr!("Date taken (YYYY-MM-DD HH:MM)")];
    let entries: Vec<(&'static str, adw::EntryRow)> = exif::EDITABLE
        .iter()
        .zip(labels)
        .map(|(key, label)| {
            let row = adw::EntryRow::builder().title(label).sensitive(false).build();
            description.add(&row);
            (*key, row)
        })
        .collect();
    page.add(&description);

    let privacy = adw::PreferencesGroup::builder().visible(false).build();
    let remove_all = adw::ButtonRow::builder()
        .title(tr!("Remove all metadata …"))
        .css_classes(["destructive-action"])
        .build();
    privacy.add(&remove_all);
    page.add(&privacy);

    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&page));
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&toasts));
    let dialog = adw::Dialog::builder()
        .title(tr!("Properties"))
        .content_width(480)
        .content_height(680)
        .child(&toolbar)
        .build();

    let this = Rc::new(Properties {
        path: path.to_owned(),
        toasts,
        camera,
        camera_rows,
        location,
        place,
        height,
        description,
        entries,
        save: save.clone(),
        privacy,
        original: RefCell::default(),
        changed: Box::new(changed),
    });

    for (_, entry) in &this.entries {
        let this = Rc::downgrade(&this);
        entry.connect_changed(move |_| {
            if let Some(this) = this.upgrade() {
                this.update_save();
            }
        });
    }
    save.connect_clicked({
        let this = this.clone();
        move |_| this.write()
    });
    copy.connect_clicked({
        let this = this.clone();
        move |button| {
            if let Some((lat, lon)) = this.position() {
                button.clipboard().set_text(&format!("{lat}, {lon}"));
                this.toast(&tr!("Coordinates copied"));
            }
        }
    });
    map.connect_clicked({
        let this = this.clone();
        move |button| {
            if let Some((lat, lon)) = this.position() {
                let url = format!("https://www.openstreetmap.org/?mlat={lat}&mlon={lon}#map=16/{lat}/{lon}");
                let window = button.root().and_downcast::<gtk::Window>();
                gtk::UriLauncher::new(&url).launch(window.as_ref(), gio::Cancellable::NONE, |_| {});
            }
        }
    });
    remove_location.connect_clicked({
        let this = this.clone();
        move |button| {
            let this = this.clone();
            confirm(
                button,
                &tr!("Remove the location?"),
                &tr!("The position is removed from the file. This cannot be undone."),
                move || this.run(&tr!("Location removed"), exif::remove_location),
            );
        }
    });
    remove_all.connect_activated({
        let this = this.clone();
        move |row| {
            let this = this.clone();
            confirm(
                row,
                &tr!("Remove all metadata?"),
                &tr!("Camera, date, location and description are removed from the file. This cannot be undone."),
                move || this.run(&tr!("Metadata removed"), exif::remove_all),
            );
        }
    });

    this.load();
    dialog.present(Some(parent));
}

fn confirm(widget: &impl IsA<gtk::Widget>, heading: &str, body: &str, yes: impl Fn() + 'static) {
    let dialog = adw::AlertDialog::new(Some(heading), Some(body));
    dialog.add_response("cancel", &tr!("Cancel"));
    dialog.add_response("remove", &tr!("Remove"));
    dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog.connect_response(Some("remove"), move |_, _| yes());
    dialog.present(Some(widget));
}

impl Properties {
    fn toast(&self, text: &str) {
        self.toasts.add_toast(adw::Toast::new(text));
    }

    fn position(&self) -> Option<(f64, f64)> {
        let info = self.original.borrow();
        Some((info.get("lat")?.parse().ok()?, info.get("lon")?.parse().ok()?))
    }

    /// Read the metadata in the helper, then fill the groups.
    fn load(self: &Rc<Self>) {
        let (this, path) = (self.clone(), self.path.clone());
        glib::spawn_future_local(async move {
            let info = gio::spawn_blocking(move || exif::read(&path)).await.unwrap_or_else(|_| Err(String::new()));
            this.fill(info);
        });
    }

    fn fill(&self, info: Result<Info, String>) {
        let writable = info.as_ref().is_ok_and(|i| i.contains_key("writable"));
        let info = info.unwrap_or_default();
        let get = |key: &str| info.get(key).map(String::as_str).unwrap_or_default();

        // Camera: "Canon EOS R6", lens, "1/250 s · f/2.8 · ISO 400 · 35 mm", flash, software.
        while let Some(row) = self.camera_rows.first_child() {
            self.camera_rows.remove(&row);
        }
        let (make, model) = (get("make"), get("model"));
        let camera = if model.to_lowercase().starts_with(&make.to_lowercase()) {
            model.to_owned()
        } else {
            format!("{make} {model}").trim().to_owned()
        };
        let mut settings = Vec::new();
        if let Some(t) = info.get("exposure").and_then(|t| t.parse::<f64>().ok()) {
            settings.push(exposure(t));
        }
        if !get("fnumber").is_empty() {
            settings.push(format!("f/{}", get("fnumber").trim_end_matches(".0")));
        }
        if !get("iso").is_empty() {
            settings.push(format!("ISO {}", get("iso")));
        }
        if !get("focal").is_empty() {
            let mut focal = format!("{} mm", get("focal"));
            if !get("focal35").is_empty() && get("focal35") != get("focal") {
                focal = tr!("{} ({} mm full frame)", focal, get("focal35"));
            }
            settings.push(focal);
        }
        let flash = match get("flash") {
            "1" => tr!("Flash fired"),
            "0" => tr!("No flash"),
            _ => String::new(),
        };
        for (title, value) in [
            (tr!("Camera"), camera),
            (tr!("Lens"), get("lens").to_owned()),
            (tr!("Exposure"), settings.join(" · ")),
            (tr!("Flash"), flash),
            (tr!("Software"), get("software").to_owned()),
        ] {
            if !value.is_empty() {
                self.camera_rows.append(&property_row(&title, &value));
            }
        }
        self.camera.set_visible(self.camera_rows.first_child().is_some());

        // Location.
        let position = info.get("lat").zip(info.get("lon")).and_then(|(a, b)| Some((a.parse::<f64>().ok()?, b.parse::<f64>().ok()?)));
        if let Some((lat, lon)) = position {
            self.place.set_subtitle(&coordinates(lat, lon));
            let alt = info.get("alt").map(|a| tr!("{} m above sea level", a));
            self.height.set_subtitle(alt.as_deref().unwrap_or_default());
            self.height.set_visible(alt.is_some());
        }
        self.location.set_visible(position.is_some());

        // Description.
        for (key, entry) in &self.entries {
            let value = get(key);
            entry.set_text(&if *key == "taken" { exif::date_for_input(value) } else { value.to_owned() });
            entry.set_sensitive(writable);
        }
        let note = (!writable).then(|| tr!("This file format cannot hold metadata."));
        self.description.set_description(note.as_deref());
        let any = ["make", "model", "taken", "description", "artist", "copyright", "lat", "software", "exposure"]
            .iter()
            .any(|k| info.contains_key(*k));
        self.privacy.set_visible(writable && any);
        *self.original.borrow_mut() = info;
        self.update_save();
    }

    /// Changed fields as (key, EXIF value); None if the date is invalid.
    fn changes(&self) -> Option<Vec<(&'static str, String)>> {
        let original = self.original.borrow();
        let mut changes = Vec::new();
        for (key, entry) in &self.entries {
            let text = entry.text().trim().to_owned();
            let value = if *key == "taken" && !text.is_empty() {
                exif::date_from_input(&text)?
            } else {
                text
            };
            if original.get(*key).map(String::as_str).unwrap_or_default() != value {
                changes.push((*key, value));
            }
        }
        Some(changes)
    }

    fn update_save(&self) {
        let changes = self.changes();
        let taken = self.entries.iter().find(|(k, _)| *k == "taken").map(|(_, e)| e);
        if let Some(entry) = taken {
            if changes.is_none() {
                entry.add_css_class("error");
            } else {
                entry.remove_css_class("error");
            }
        }
        self.save.set_sensitive(changes.is_some_and(|c| !c.is_empty()));
    }

    fn write(self: &Rc<Self>) {
        let Some(changes) = self.changes().filter(|c| !c.is_empty()) else { return };
        let path = self.path.clone();
        self.run_with(&tr!("Saved"), move || exif::write(&path, &changes));
    }

    fn run(self: &Rc<Self>, done: &str, action: fn(&Path) -> Result<(), String>) {
        let path = self.path.clone();
        self.run_with(done, move || action(&path));
    }

    /// Change the file in the helper, then show the result and read again.
    fn run_with(self: &Rc<Self>, done: &str, action: impl FnOnce() -> Result<(), String> + Send + 'static) {
        let (this, done) = (self.clone(), done.to_owned());
        self.save.set_sensitive(false);
        glib::spawn_future_local(async move {
            match gio::spawn_blocking(action).await.unwrap_or_else(|_| Err(String::new())) {
                Ok(()) => {
                    this.toast(&done);
                    (this.changed)();
                }
                Err(e) => this.toast(&tr!("Not changed: {}", e)),
            }
            this.load();
        });
    }
}
