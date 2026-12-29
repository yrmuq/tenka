mod about;
mod chrome;
mod cli;
mod comparison;
mod comparison_layout;
mod estimate;
mod file_drop;
mod icons;
mod image_info;
mod jobs;
mod language;
mod queue;
mod segments;
mod summary;
mod theme;
mod thumbnails;
mod updates;
#[cfg(target_os = "linux")]
mod window_icon;
mod window_size;
mod workspace;

use std::{
    collections::HashSet,
    ffi::OsStr,
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, TryRecvError},
    },
    time::{Duration, Instant},
};

use eframe::egui::{self, Button, Context, Rect, RichText, ScrollArea, ThemePreference, Ui};
use estimate::{Estimate, InputSize};
use file_drop::take_dropped_paths;
use jobs::{Conversion, Event, Failure, InputFile, InputProbe, ScanRequest, ScannedInputs};
use language::Catalog;
use summary::Summary;
use tenka_core::{OptimizationMode, Options, OutputFormat};
use window_size::{DEFAULT_SIZE as MAIN_WINDOW_SIZE, ToolsPosition, WindowSize};

const STABLE: bool = cfg!(feature = "stable-channel");
const APP_ID: &str = if STABLE {
    "io.github.yrmuq.tenka"
} else {
    "io.github.yrmuq.tenka.Dev"
};

fn app_version() -> &'static str {
    if STABLE || !env!("CARGO_PKG_VERSION_PRE").is_empty() {
        env!("CARGO_PKG_VERSION")
    } else {
        // Zero is reserved for unnumbered local builds. CI injects the draft version.
        concat!(env!("CARGO_PKG_VERSION"), "-dev.0")
    }
}
const APP_ICON: &[u8] = include_bytes!("../../../assets/io.github.yrmuq.tenka.png");

fn app_title(uppercase: bool) -> &'static str {
    match (STABLE, uppercase) {
        (true, false) => "Tenka",
        (true, true) => "TENKA",
        (false, false) => "Tenka dev",
        (false, true) => "TENKA dev",
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("[E209] Could not start {}: {error}", app_title(false));
        std::process::exit(1);
    }
}

fn run() -> eframe::Result {
    let mut args = std::env::args_os().skip(1);
    let command = args.next();
    match command.as_deref().and_then(OsStr::to_str) {
        Some("convert") => std::process::exit(cli::run(args)),
        Some("--help" | "-h") => {
            cli::print_help();
            return Ok(());
        }
        Some("--compare") => {
            #[cfg(target_os = "linux")]
            window_icon::register_appimage_icon();
            let icon = eframe::icon_data::from_png_bytes(APP_ICON)
                .expect("the embedded Tenka icon is valid PNG");
            let language = args
                .next()
                .and_then(|value| value.into_string().ok())
                .unwrap_or_else(|| "system".into());
            let theme = args.next();
            let theme = parse_theme(theme.as_deref().and_then(OsStr::to_str));
            return comparison::run(icon, &language, theme, args.map(PathBuf::from).collect());
        }
        Some("--window") => {}
        Some(_) => {
            let arg = command.unwrap_or_default();
            eprintln!(
                "[E223] Unknown command or option: {}",
                arg.to_string_lossy()
            );
            cli::print_help();
            std::process::exit(2);
        }
        None => {}
    }

    #[cfg(target_os = "linux")]
    window_icon::register_appimage_icon();

    let icon =
        eframe::icon_data::from_png_bytes(APP_ICON).expect("the embedded Tenka icon is valid PNG");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id(APP_ID)
            .with_decorations(false)
            .with_icon(icon),
        window_builder: Some(Box::new(|window| {
            window
                .with_inner_size(MAIN_WINDOW_SIZE)
                .with_min_inner_size(window_size::MIN_SIZE)
                .with_resizable(true)
                .with_maximized(false)
                .with_fullscreen(false)
        })),
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        app_title(false),
        options,
        Box::new(|context| Ok(Box::new(Tenka::new(context)))),
    )
}

enum Status {
    Pending,
    Excluded,
    ScanFailed { root: PathBuf, error: Failure },
    Running,
    Done(Result<Option<Conversion>, Failure>),
}

impl Conversion {
    fn savings(&self) -> i64 {
        self.source_bytes as i64 - self.bytes as i64
    }
}

impl Status {
    fn output(&self) -> Option<&Conversion> {
        match self {
            Self::Done(Ok(Some(output))) => Some(output),
            _ => None,
        }
    }

    fn failure(&self) -> Option<&Failure> {
        match self {
            Self::Done(Err(error)) | Self::ScanFailed { error, .. } => Some(error),
            _ => None,
        }
    }
}

struct QueueEntry {
    input: InputFile,
    size: Arc<OnceLock<InputSize>>,
    status: Status,
}

struct Batch {
    events: Receiver<Event>,
    cancelled: Arc<AtomicBool>,
    queue_end: usize,
    estimate: Estimate,
    started: Instant,
    current: Option<Instant>,
    eta: Option<(Instant, u64)>,
}

impl Batch {
    fn estimate_seconds(&mut self, queue: &[QueueEntry]) -> Option<u64> {
        if self.cancelled.load(Ordering::Relaxed) {
            return None;
        }
        let now = Instant::now();
        if self
            .eta
            .is_none_or(|(time, _)| now.duration_since(time) >= Duration::from_secs(1))
        {
            let seconds = self.estimate.seconds(
                queue[..self.queue_end]
                    .iter()
                    .filter(|entry| matches!(entry.status, Status::Pending | Status::Running))
                    .map(|entry| entry.size.get().copied().unwrap_or_default()),
            )?;
            self.eta = Some((now, seconds));
        }
        let elapsed = self.current.map_or(0, |t| t.elapsed().as_secs());
        Some(self.eta?.1.saturating_sub(elapsed).max(1))
    }
}

struct Tenka {
    language: String,
    theme: ThemePreference,
    system_theme: theme::SystemTheme,
    catalog: Catalog,
    about: about::About,
    image_info: image_info::ImageInfo,
    window_size: WindowSize,
    queue: Vec<QueueEntry>,
    pending: usize,
    errors: usize,
    excluded: usize,
    known: HashSet<PathBuf>,
    removed: HashSet<PathBuf>,
    queue_jump: Option<usize>,
    scan_requests: Sender<ScanRequest>,
    scanned_inputs: Receiver<ScannedInputs>,
    scans_pending: usize,
    input_probes: Sender<Vec<InputProbe>>,
    file_column_fraction: f32,
    sidebar_width: f32,
    thumbnails: thumbnails::Thumbnails,
    saved_bytes: i64,
    folder: Option<PathBuf>,
    format: OutputFormat,
    mode: OptimizationMode,
    folder_failure: Option<Failure>,
    folder_requests: Vec<Receiver<Result<(), Failure>>>,
    folder_picker: Option<(Receiver<Option<PathBuf>>, bool)>,
    add_dialog: Option<Receiver<Vec<PathBuf>>>,
    worker: Option<Batch>,
    batch_summary: Summary,
    completed_summary: Option<Summary>,
    open_batch_errors: bool,
    comparison_windows: Vec<Child>,
    comparison_failure: Option<Failure>,
}

impl Tenka {
    fn new(context: &eframe::CreationContext<'_>) -> Self {
        let read = |key| context.storage.and_then(|storage| storage.get_string(key));
        let language = read("language")
            .filter(|value| matches!(value.as_str(), "en" | "ru"))
            .unwrap_or_else(|| "system".into());
        let theme = parse_theme(read("theme").as_deref());
        let format = read("output_format");
        let format = OutputFormat::ALL
            .into_iter()
            .find(|item| Some(item.extension()) == format.as_deref())
            .unwrap_or_default();
        let mode = match read("optimization_mode").as_deref() {
            Some("balance") => OptimizationMode::Balance,
            Some("cheap") => OptimizationMode::Cheap,
            _ => OptimizationMode::Best,
        };
        context.egui_ctx.set_theme(theme);
        theme::install_fonts(&context.egui_ctx);
        theme::apply_light_text_contrast(&context.egui_ctx);
        for appearance in [egui::Theme::Light, egui::Theme::Dark] {
            context.egui_ctx.style_mut_of(appearance, |style| {
                style.spacing.item_spacing = egui::vec2(10.0, 8.0);
                style.spacing.button_padding = egui::vec2(8.0, 3.0);
                style
                    .text_styles
                    .get_mut(&egui::TextStyle::Body)
                    .unwrap()
                    .size = 14.0;
                style
                    .text_styles
                    .get_mut(&egui::TextStyle::Button)
                    .unwrap()
                    .size = 14.0;
                style.visuals.selection.bg_fill = if appearance == egui::Theme::Light {
                    egui::Color32::from_rgb(209, 228, 251)
                } else {
                    style.visuals.override_text_color = Some(egui::Color32::from_gray(213));
                    egui::Color32::from_rgb(31, 68, 108)
                };
            });
        }
        let mut window_size = WindowSize::new();
        window_size.load(context.storage);
        if window_size.uppercase_title() {
            context
                .egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::Title(app_title(true).into()));
        }
        let (scan_requests, scanned_inputs) = jobs::input_scanner(&context.egui_ctx);
        Self {
            catalog: Catalog::new(&language),
            about: about::About::default(),
            image_info: image_info::ImageInfo::default(),
            window_size,
            language,
            theme,
            system_theme: theme::SystemTheme::new(&context.egui_ctx),
            queue: Vec::new(),
            pending: 0,
            errors: 0,
            excluded: 0,
            known: HashSet::new(),
            removed: HashSet::new(),
            queue_jump: None,
            scan_requests,
            scanned_inputs,
            scans_pending: 0,
            input_probes: jobs::probe_inputs(&context.egui_ctx),
            sidebar_width: read("sidebar_width")
                .and_then(|value| value.parse::<f32>().ok())
                .filter(|value| value.is_finite())
                .unwrap_or(workspace::SIDEBAR_WIDTH),
            thumbnails: thumbnails::Thumbnails::default(),
            saved_bytes: 0,
            file_column_fraction: read("file_column_fraction")
                .and_then(|value| value.parse::<f32>().ok())
                .filter(|value| value.is_finite() && (0.0..=1.0).contains(value))
                .unwrap_or(0.5),
            folder: None,
            format,
            mode,
            folder_failure: None,
            folder_requests: Vec::new(),
            folder_picker: None,
            add_dialog: None,
            worker: None,
            batch_summary: Summary::default(),
            completed_summary: None,
            open_batch_errors: false,
            comparison_windows: Vec::new(),
            comparison_failure: None,
        }
    }

    fn label(&self, id: u16) -> &'static str {
        self.catalog.text(id)
    }

    fn pending_count(&self) -> usize {
        self.pending
    }

    fn reindex(&mut self) {
        self.saved_bytes = self
            .queue
            .iter()
            .filter_map(|entry| entry.status.output())
            .map(Conversion::savings)
            .sum();
        self.pending = self
            .queue
            .iter()
            .filter(|e| matches!(e.status, Status::Pending))
            .count();
        self.errors = self
            .queue
            .iter()
            .filter(|e| e.status.failure().is_some())
            .count();
        self.excluded = self
            .queue
            .iter()
            .filter(|e| matches!(e.status, Status::Excluded))
            .count();
        self.known = self
            .queue
            .iter()
            .filter(|e| !matches!(e.status, Status::ScanFailed { .. }))
            .map(|e| e.input.key.clone())
            .collect();
    }

    fn exclude_output(&mut self) {
        for entry in &mut self.queue {
            if matches!(entry.status, Status::Pending | Status::Excluded) {
                entry.status = if self
                    .folder
                    .as_deref()
                    .is_some_and(|path| entry.input.is_nested_output(path))
                {
                    Status::Excluded
                } else {
                    Status::Pending
                };
            }
        }
        self.reindex();
    }

    fn conversion_errors(&mut self, ui: &mut Ui, area: Rect) {
        let open = std::mem::take(&mut self.open_batch_errors);
        let errors = self.queue.iter().enumerate().filter_map(|(index, entry)| {
            entry
                .status
                .failure()
                .map(|error| (index, entry.input.path.as_path(), error))
        });
        let count = self.errors;
        if count == 0 {
            return;
        }
        let button = ui
            .scope_builder(
                egui::UiBuilder::new()
                    .max_rect(area)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    let button = icons::errors(ui, self.label(124));
                    ui.colored_label(ui.visuals().error_fg_color, count.to_string());
                    button
                },
            )
            .inner;
        let id = ui.make_persistent_id("conversion_errors_popup");
        if open {
            egui::Popup::open_id(ui.ctx(), id);
        }
        let jump = egui::Popup::from_toggle_button_response(&button)
            .id(id)
            .align(egui::RectAlign::TOP_END)
            .gap(6.0)
            .frame(egui::Frame::popup(ui.style()).fill(ui.visuals().panel_fill))
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| self.error_panel(ui, &errors.collect::<Vec<_>>()))
            .and_then(|response| response.inner);
        if let Some(index) = jump {
            self.queue_jump = Some(index);
            ui.ctx().request_repaint();
        }
    }

    fn error_panel(&self, ui: &mut Ui, errors: &[(usize, &Path, &Failure)]) -> Option<usize> {
        const WIDTH: f32 = 520.0;
        const FILE_WIDTH: f32 = 170.0;
        const ROW_HEIGHT: f32 = 28.0;
        ui.set_width(WIDTH);
        ui.horizontal(|ui| {
            ui.label(theme::text(self.label(124), 15.0, 600.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icons::share(ui, self.label(125)).clicked() {
                    let text = errors
                        .iter()
                        .map(|(_, path, error)| {
                            format!("{}\t{}", path_label(path), error.description(&self.catalog))
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    ui.ctx().copy_text(text);
                }
            });
        });
        ui.separator();
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.style_mut().interaction.selectable_labels = false;
        ScrollArea::vertical()
            .max_height(224.0)
            .min_scrolled_height(0.0)
            .show_rows(ui, ROW_HEIGHT, errors.len(), |ui, rows| {
                let mut selected = None;
                for &(index, path, error) in &errors[rows] {
                    let (row, response) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), ROW_HEIGHT),
                        egui::Sense::click(),
                    );
                    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            true,
                            format!("{} · {}", file_name(path), error.summary(&self.catalog)),
                        )
                    });
                    if response.hovered() || response.has_focus() {
                        ui.painter()
                            .rect_filled(row, 0, ui.visuals().widgets.hovered.weak_bg_fill);
                    }
                    if response.clicked() {
                        selected = Some(index);
                        ui.close();
                    }
                    let split = row.left() + FILE_WIDTH;
                    let file = Rect::from_x_y_ranges(row.left()..=split, row.y_range());
                    let reason = Rect::from_x_y_ranges(split..=row.right(), row.y_range());
                    queue_cell(ui, file, |ui| {
                        ui.add(egui::Label::new(display_name(ui, path)).truncate())
                            .on_hover_text(display_path(ui, path));
                    });
                    queue_cell(ui, reason, |ui| self.show_error(ui, error));
                }
                selected
            })
            .inner
    }

    fn show_completion(&mut self, context: &Context) {
        let Some(summary) = &self.completed_summary else {
            return;
        };
        let id = egui::Id::unique("conversion_summary");
        let section_gap = 12.0;
        let response = crate::theme::modal(context, id).show(context, |ui| {
            ui.set_width(360.0);
            let header_x = ui.available_rect_before_wrap().x_range();
            let header = ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icons::close(ui, self.label(142)).clicked() {
                        ui.close_kind(egui::UiKind::Modal);
                    }
                });
            });
            let title = egui::Label::new(RichText::new(self.label(135)).heading());
            let title_area =
                Rect::from_x_y_ranges(header_x.expand(-28.0), header.response.rect.y_range());
            ui.place(title_area, title);
            ui.add_space(section_gap);
            self.show_completion_totals(ui, summary, id.with("table_width"));
            // The totals count attempts. The error panel lists unresolved queue entries.
            let open_errors = self.errors > 0
                && ui
                    .vertical_centered(|ui| {
                        ui.add_space(section_gap);
                        ui.button(
                            theme::text(
                                format!("{} · {}", self.label(124), self.errors),
                                14.0,
                                530.0,
                            )
                            .color(ui.visuals().error_fg_color),
                        )
                    })
                    .inner
                    .clicked();
            let open_folder = summary.folder().is_some_and(|_| {
                ui.add_space(section_gap);
                ui.vertical_centered(|ui| {
                    ui.add(
                        Button::new(
                            theme::text(self.label(143), 14.0, 600.0).color(theme::ACCENT_TEXT),
                        )
                        .fill(theme::CONVERT_ACCENT)
                        .corner_radius(9)
                        .min_size(egui::vec2(96.0, 36.0)),
                    )
                })
                .inner
                .clicked()
            });
            (open_errors, open_folder)
        });
        let (open_errors, open_folder) = response.inner;
        if open_folder && let Some(folder) = summary.folder() {
            self.folder_failure = None;
            self.folder_requests
                .push(jobs::open_folder(context, folder.to_owned()));
        }
        if open_errors || open_folder || response.should_close() {
            self.completed_summary = None;
            self.open_batch_errors = open_errors;
            context.request_repaint();
        }
    }

    fn show_completion_totals(&self, ui: &mut Ui, summary: &Summary, width_id: egui::Id) {
        const SPACING: egui::Vec2 = egui::vec2(28.0, 12.0);
        let p = workspace::Palette::new(ui);
        let width = ui.data(|data| data.get_temp::<f32>(width_id).unwrap_or_default());
        let inset = if width > 0.0 {
            ((ui.available_width() - width) * 0.5).max(SPACING.x * 0.5)
        } else {
            SPACING.x * 0.5
        };
        let mut area = ui.available_rect_before_wrap();
        area.min.x += inset;
        let mut row_dividers = Vec::with_capacity(4);
        let grid = ui
            .scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                egui::Grid::new("summary_totals")
                    .num_columns(2)
                    .spacing(SPACING)
                    .show(ui, |ui| {
                        let top = ui.cursor().top();
                        ui.label(self.label(136));
                        let files = ui.horizontal(|ui| {
                            ui.label(summary.attempted().to_string());
                            icons::right_arrow(ui);
                            ui.label(
                                theme::text(summary.converted.to_string(), 14.0, 600.0)
                                    .color(p.ink),
                            );
                        });
                        ui.end_row();
                        row_dividers.push(ui.cursor().top());
                        ui.label(self.label(137));
                        ui.horizontal(|ui| {
                            ui.label(self.catalog.file_size(summary.source_bytes));
                            icons::right_arrow(ui);
                            ui.label(
                                theme::text(
                                    self.catalog.file_size(summary.output_bytes),
                                    14.0,
                                    600.0,
                                )
                                .color(p.ink),
                            );
                        });
                        ui.end_row();
                        row_dividers.push(ui.cursor().top());
                        if summary.source_bytes > 0 {
                            let savings = summary.source_bytes.abs_diff(summary.output_bytes);
                            let percent =
                                (savings as f64 / summary.source_bytes as f64 * 100.0).round();
                            let label = if summary.output_bytes > summary.source_bytes {
                                139
                            } else {
                                138
                            };
                            ui.label(self.label(label));
                            ui.label(
                                theme::text(
                                    format!("{} ({percent:.0}%)", self.catalog.file_size(savings)),
                                    14.0,
                                    600.0,
                                )
                                .color(if label == 138 {
                                    p.success
                                } else {
                                    ui.visuals().warn_fg_color
                                }),
                            );
                            ui.end_row();
                            row_dividers.push(ui.cursor().top());
                        }
                        ui.label(self.label(140));
                        ui.label(self.catalog.elapsed(summary.elapsed.as_secs()));
                        ui.end_row();
                        if summary.skipped > 0 {
                            row_dividers.push(ui.cursor().top());
                            ui.label(self.label(141));
                            ui.label(summary.skipped.to_string());
                            ui.end_row();
                        }
                        let bottom = ui.cursor().top();
                        (files.response.rect.left(), top..=bottom)
                    })
            })
            .inner;
        let body = grid.response.rect;
        if (width - body.width()).abs() > 0.5 {
            ui.data_mut(|data| data.insert_temp(width_id, body.width()));
            ui.request_discard("measure completion table width");
        }

        let (values_x, rows) = grid.inner;
        let border = Rect::from_x_y_ranges(body.x_range().expand(SPACING.x * 0.5), rows);
        let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
        ui.painter()
            .rect_stroke(border, 10, stroke, egui::StrokeKind::Inside);
        ui.painter()
            .vline(values_x - SPACING.x * 0.5, border.y_range(), stroke);
        for row in row_dividers {
            ui.painter().hline(border.x_range(), row, stroke);
        }
    }

    fn output_dialog_directory(&self) -> Option<&Path> {
        self.folder.as_deref().or_else(|| {
            self.queue
                .first()?
                .input
                .path
                .parent()
                .filter(|path| !path.as_os_str().is_empty())
        })
    }

    fn start_output_folder_picker(&mut self, context: &Context, start_after_pick: bool) {
        if self.folder_picker.is_some() {
            return;
        }
        let directory = self.output_dialog_directory().map(Path::to_path_buf);
        self.folder_picker = Some((jobs::pick_folder(context, directory), start_after_pick));
    }

    fn poll_dialogs(&mut self, context: &Context) {
        if let Some((receiver, start_after_pick)) = &self.folder_picker {
            let start_after_pick = *start_after_pick;
            match receiver.try_recv() {
                Ok(Some(folder)) => {
                    self.folder_picker = None;
                    self.folder = Some(folder);
                    self.exclude_output();
                    self.folder_failure = None;
                    if start_after_pick
                        && self.worker.is_none()
                        && self.scans_pending == 0
                        && self.pending_count() > 0
                    {
                        self.start_conversion(context);
                    }
                    context.request_repaint();
                }
                Ok(None) | Err(TryRecvError::Disconnected) => self.folder_picker = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(receiver) = &self.add_dialog {
            match receiver.try_recv() {
                Ok(paths) => {
                    self.add_dialog = None;
                    self.scan_paths(paths);
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.add_dialog = None,
            }
        }
    }

    fn poll_folder_requests(&mut self) {
        self.folder_requests
            .retain(|request| match request.try_recv() {
                Ok(result) => {
                    if let Err(error) = result {
                        self.folder_failure = Some(error);
                    }
                    false
                }
                Err(TryRecvError::Empty) => true,
                Err(TryRecvError::Disconnected) => false,
            });
    }

    fn start_conversion(&mut self, context: &Context) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        self.exclude_output();
        if self.pending == 0 {
            return;
        }
        self.folder_failure = None;
        let entries: Vec<_> = self
            .queue
            .iter()
            .enumerate()
            .filter(|(_, entry)| matches!(entry.status, Status::Pending))
            .map(|(index, entry)| (index, entry.input.clone()))
            .collect();
        let cancelled = Arc::new(AtomicBool::new(false));
        self.worker = Some(Batch {
            queue_end: self.queue.len(),
            estimate: Estimate::default(),
            started: Instant::now(),
            current: None,
            eta: None,
            events: jobs::convert(
                context,
                entries,
                Some(folder),
                Options {
                    format: self.format,
                    auto_resize: false,
                },
                self.mode,
                Arc::clone(&cancelled),
            ),
            cancelled,
        });
    }

    fn show_add_menu(&mut self, button: &egui::Response) {
        let context = button.ctx.clone();
        egui::Popup::menu(button).show(|ui| {
            if self.add_dialog.is_some() {
                ui.close();
                return;
            }
            if ui.button(self.label(151)).clicked() {
                ui.close();
                self.add_dialog = Some(jobs::pick_images(
                    &context,
                    self.label(65).into(),
                    jobs::IMAGE_EXTENSIONS,
                ));
            } else if ui.button(self.label(144)).clicked() {
                ui.close();
                self.add_dialog = Some(jobs::pick_folder_paths(&context));
            }
        });
    }

    fn scan_paths(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        self.request_scan(ScanRequest::Add(paths));
    }

    fn remove_entry(&mut self, index: usize) {
        let entry = self.queue.remove(index);
        self.thumbnails.remove(&entry.input.path);
        self.removed.insert(entry.input.key);
        self.reindex();
        self.finish_summary();
    }

    fn request_scan(&mut self, request: ScanRequest) {
        if self.scan_requests.send(request).is_ok() {
            self.scans_pending += 1;
        } else {
            self.input_scanner_stopped();
        }
    }

    fn retry_failures(&mut self, context: &Context) {
        let mut roots = std::collections::BTreeMap::<_, Vec<_>>::new();
        for entry in &mut self.queue {
            match &entry.status {
                Status::Done(Err(_)) => {
                    self.thumbnails.remove(&entry.input.path);
                    entry.status = Status::Pending;
                }
                Status::ScanFailed { root, .. } => {
                    roots
                        .entry(root.clone())
                        .or_default()
                        .push(entry.input.path.clone());
                }
                _ => {}
            }
        }
        self.exclude_output();
        if roots.is_empty() {
            self.convert_or_pick_folder(context);
        } else {
            self.request_scan(ScanRequest::RetryFolders(roots));
        }
    }

    fn convert_or_pick_folder(&mut self, context: &Context) {
        if self.pending == 0 {
            return;
        }
        if self.folder.is_some() {
            self.start_conversion(context);
        } else {
            self.start_output_folder_picker(context, true);
        }
    }

    fn input_scanner_stopped(&mut self) {
        self.scans_pending = 0;
        self.folder_failure = Some(Failure {
            label: 148,
            detail: String::new(),
        });
    }

    fn poll_scans(&mut self, context: &Context) {
        while self.scans_pending > 0 {
            match self.scanned_inputs.try_recv() {
                Ok(scanned) => {
                    self.scans_pending -= 1;
                    let retry = scanned.retry;
                    self.apply_scan(scanned);
                    if retry
                        && self.scans_pending == 0
                        && self.folder_picker.is_none()
                        && self.add_dialog.is_none()
                    {
                        self.convert_or_pick_folder(context);
                    }
                    self.finish_summary();
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => self.input_scanner_stopped(),
            }
        }
    }

    fn apply_scan(&mut self, mut scanned: ScannedInputs) {
        self.queue.retain(|entry| {
            !matches!(&entry.status, Status::ScanFailed { root, .. } if scanned.roots.contains(root))
        });
        if scanned.retry {
            scanned
                .files
                .retain(|file| !self.removed.contains(&file.key));
        }
        self.add_inputs(scanned.files);
        self.queue
            .extend(scanned.failures.into_iter().map(|failure| QueueEntry {
                input: failure.input,
                size: Arc::new(OnceLock::new()),
                status: Status::ScanFailed {
                    root: failure.root,
                    error: failure.error,
                },
            }));
        self.exclude_output();
    }

    fn add_inputs(&mut self, files: impl IntoIterator<Item = InputFile>) {
        let entries: Vec<_> = files
            .into_iter()
            .filter(|input| {
                self.removed.remove(&input.key);
                self.known.insert(input.key.clone())
            })
            .map(|input| QueueEntry {
                input,
                size: Arc::new(OnceLock::new()),
                status: Status::Pending,
            })
            .collect();
        let probes = entries
            .iter()
            .map(|entry| InputProbe {
                path: entry.input.path.clone(),
                result: Arc::downgrade(&entry.size),
            })
            .collect();
        self.pending += entries.len();
        self.queue.extend(entries);
        let _ = self.input_probes.send(probes);
    }

    fn finish_summary(&mut self) {
        if self.worker.is_none()
            && self.scans_pending == 0
            && self.pending_count() == 0
            && self.batch_summary.attempted() > 0
        {
            self.completed_summary = Some(std::mem::take(&mut self.batch_summary));
        }
    }

    fn poll_worker(&mut self) {
        while let Some(worker) = &mut self.worker {
            match worker.events.try_recv() {
                Ok(Event::Started(index)) => {
                    worker.current = Some(Instant::now());
                    self.queue[index].status = Status::Running;
                }
                Ok(Event::Converted(index, result)) => {
                    let result = result.map(|completed| {
                        worker.estimate.record(completed.timing);
                        completed.output
                    });
                    worker.eta = None;
                    worker.current = None;
                    self.pending = self.pending.saturating_sub(1);
                    self.errors += usize::from(result.is_err());
                    if let Ok(Some(output)) = &result {
                        self.saved_bytes += output.savings();
                    }
                    self.batch_summary.record(&result);
                    self.queue[index].status = Status::Done(result);
                }
                Ok(Event::Interrupted(index)) => self.queue[index].status = Status::Pending,
                Ok(Event::Finished(elapsed)) => {
                    self.batch_summary.elapsed += elapsed;
                    self.worker = None;
                    self.finish_summary();
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.batch_summary.elapsed += worker.started.elapsed();
                    let mut conversion = false;
                    for entry in &mut self.queue {
                        if matches!(entry.status, Status::Running) {
                            let failed = Err(Failure {
                                label: 61,
                                detail: String::new(),
                            });
                            self.batch_summary.record(&failed);
                            entry.status = Status::Done(failed);
                            conversion = true;
                        }
                    }
                    if !conversion {
                        self.folder_failure = Some(Failure {
                            label: 61,
                            detail: String::new(),
                        });
                    }
                    self.worker = None;
                    self.reindex();
                    self.finish_summary();
                }
            }
        }
    }

    fn open_comparison(&mut self, paths: &[PathBuf]) {
        self.comparison_failure = None;
        let child = std::env::current_exe().and_then(|executable| {
            Command::new(executable)
                .args(["--compare", &self.language, theme_name(self.theme)])
                .args(paths)
                .env(
                    comparison::TITLE_CASE_ENV,
                    comparison::title_case_code(self.window_size.uppercase_title()),
                )
                .stdin(Stdio::piped())
                .spawn()
        });
        match child {
            Ok(child) => self.comparison_windows.push(child),
            Err(error) => {
                self.comparison_failure = Some(Failure {
                    label: 101,
                    detail: error.to_string(),
                });
            }
        }
    }

    fn poll_comparison_windows(&mut self, context: &Context) {
        self.comparison_windows.retain_mut(|child| {
            let (label, detail) = match child.try_wait() {
                Ok(None) => return true,
                Ok(Some(status)) if status.success() => return false,
                Ok(Some(status)) => (102, status.to_string()),
                Err(error) => (103, error.to_string()),
            };
            self.comparison_failure = Some(Failure { label, detail });
            false
        });
        if !self.comparison_windows.is_empty() {
            context.request_repaint_after(Duration::from_secs(1));
        }
    }

    fn show_error(&self, ui: &mut Ui, error: &Failure) {
        ui.add(
            egui::Label::new(
                RichText::new(error.summary(&self.catalog)).color(ui.visuals().error_fg_color),
            )
            .truncate(),
        )
        .on_hover_text(error.description(&self.catalog));
    }
}

impl eframe::App for Tenka {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let context = &ui.ctx().clone();
        self.window_size.update(context);
        self.system_theme.apply(context, self.theme);
        self.poll_dialogs(context);
        let dropped = take_dropped_paths(context);
        if self.worker.is_none() {
            self.scan_paths(dropped);
        }
        self.poll_scans(context);
        self.poll_worker();
        self.poll_folder_requests();
        let previous_language = self.language.clone();
        let previous_theme = self.theme;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| self.show_convert(ui));
        self.show_completion(context);
        let previous_title = self.window_size.uppercase_title();
        self.about
            .show(context, &self.catalog, &mut self.window_size);
        let uppercase = self.window_size.uppercase_title();
        if uppercase != previous_title {
            context.send_viewport_cmd(egui::ViewportCommand::Title(app_title(uppercase).into()));
        }
        if uppercase != previous_title
            || self.language != previous_language
            || self.theme != previous_theme
        {
            let theme = theme_name(self.theme);
            let case = comparison::title_case_code(uppercase);
            for child in &mut self.comparison_windows {
                if let Some(input) = &mut child.stdin {
                    let _ = writeln!(input, "{} {theme} {case}", self.language);
                }
            }
        }
        self.image_info.show(context, &self.catalog);
        self.poll_comparison_windows(context);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string("language", self.language.clone());
        storage.set_string("theme", theme_name(self.theme).into());
        storage.set_string("output_format", self.format.extension().into());
        let mode = match self.mode {
            OptimizationMode::Best => "best",
            OptimizationMode::Balance => "balance",
            OptimizationMode::Cheap => "cheap",
        };
        storage.set_string("optimization_mode", mode.into());
        storage.set_string(
            "file_column_fraction",
            self.file_column_fraction.to_string(),
        );
        storage.set_string("sidebar_width", self.sidebar_width.to_string());
        self.window_size.save(storage);
    }
}

fn parse_theme(name: Option<&str>) -> ThemePreference {
    match name {
        Some("light") => ThemePreference::Light,
        Some("dark") => ThemePreference::Dark,
        _ => ThemePreference::System,
    }
}

fn theme_name(theme: ThemePreference) -> &'static str {
    match theme {
        ThemePreference::System => "system",
        ThemePreference::Light => "light",
        ThemePreference::Dark => "dark",
    }
}

fn theme_id(theme: ThemePreference) -> u16 {
    match theme {
        ThemePreference::System => 5,
        ThemePreference::Light => 6,
        ThemePreference::Dark => 7,
    }
}

fn queue_cell(ui: &mut Ui, cell: Rect, contents: impl FnOnce(&mut Ui)) {
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(cell.shrink2(egui::vec2(8.0, 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(cell));
            contents(ui);
        },
    );
}

fn path_label(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn display_name(ui: &Ui, path: &Path) -> String {
    display_text(ui, file_name(path))
}

fn display_path(ui: &Ui, path: &Path) -> String {
    display_text(ui, path_label(path))
}

fn display_text(ui: &Ui, text: String) -> String {
    if text.is_ascii() {
        return text;
    }
    // Keep distinct names identifiable even if the system has no font for a script.
    ui.fonts_mut(|fonts| {
        let font = egui::FontId::proportional(14.0);
        let mut result = String::new();
        for c in text.chars() {
            if c.is_alphanumeric() && !fonts.has_glyph(&font, c) {
                result.extend(c.escape_unicode());
            } else {
                result.push(c);
            }
        }
        result
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event as InputEvent, FullOutput, Modifiers, PointerButton, Pos2, RawInput, Shape};

    pub(super) fn click(pos: Pos2) -> Vec<InputEvent> {
        let button = |pressed| InputEvent::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        vec![InputEvent::PointerMoved(pos), button(true), button(false)]
    }

    pub(super) fn render_ui(
        context: &Context,
        input: RawInput,
        draw: impl FnMut(&mut Ui),
    ) -> FullOutput {
        let mut output = context.run_ui(input, draw);
        output.textures_delta.clear();
        output
    }

    fn text_position(output: &FullOutput, label: &str) -> Option<Pos2> {
        output.shapes.iter().find_map(|shape| {
            let Shape::Text(text) = &shape.shape else {
                return None;
            };
            let center = text.pos + text.galley.rect.center().to_vec2();
            (text.galley.text() == label && shape.clip_rect.contains(center)).then_some(center)
        })
    }

    #[test]
    fn conversion_choices_restore_on_startup_and_default_for_old_settings() {
        use eframe::{App as _, Storage};

        #[derive(Default)]
        struct MemoryStorage(std::collections::HashMap<String, String>);

        impl Storage for MemoryStorage {
            fn get_string(&self, key: &str) -> Option<String> {
                self.0.get(key).cloned()
            }

            fn set_string(&mut self, key: &str, value: String) {
                self.0.insert(key.into(), value);
            }

            fn remove_string(&mut self, key: &str) {
                self.0.remove(key);
            }

            fn flush(&mut self) {}
        }

        let start = |storage: &dyn Storage| {
            let mut creation = eframe::CreationContext::_new_kittest(Context::default());
            creation.storage = Some(storage);
            Tenka::new(&creation)
        };
        let mut storage = MemoryStorage::default();
        storage.set_string("language", "en".into());
        let mut app = start(&storage);
        assert_eq!(app.mode, OptimizationMode::Best);
        assert_eq!(app.format, OutputFormat::JpegXl);

        assert_eq!(app.file_column_fraction, 0.5);
        assert_eq!(app.sidebar_width, workspace::SIDEBAR_WIDTH);
        app.sidebar_width = 354.0;
        app.file_column_fraction = 0.63;
        app.mode = OptimizationMode::Cheap;
        app.format = OutputFormat::Webp;
        app.save(&mut storage);
        let restarted = start(&storage);
        assert_eq!(restarted.file_column_fraction, 0.63);
        assert_eq!(restarted.sidebar_width, 354.0);
        assert_eq!(restarted.mode, OptimizationMode::Cheap);
        assert_eq!(restarted.format, OutputFormat::Webp);
        assert_eq!(restarted.language, "en");
        assert!(!restarted.window_size.uppercase_title());
        assert_eq!(restarted.window_size.tools_position(), ToolsPosition::Right);

        storage.set_string("window_width", "760".into());
        storage.set_string("window_height", "620".into());
        let check_size = |settings: &MemoryStorage| {
            let mut saved = MemoryStorage::default();
            start(settings).save(&mut saved);
            (
                saved.get_string("window_width").unwrap(),
                saved.get_string("window_height").unwrap(),
            )
        };
        assert_eq!(check_size(&storage), ("760".into(), "620".into()));
        storage.remove_string("sidebar_width");
        assert_eq!(check_size(&storage), ("1080".into(), "720".into()));

        storage.set_string("window_resizable", "true".into());
        storage.set_string("window_width", "900".into());
        storage.set_string("window_height", "640".into());
        storage.set_string("uppercase_title", "true".into());
        storage.set_string("tools_position", "center".into());
        let custom = start(&storage);
        assert!(custom.window_size.uppercase_title());
        assert_eq!(custom.window_size.tools_position(), ToolsPosition::Center);
    }

    #[test]
    fn output_dialog_starts_at_the_first_remaining_file() {
        let context = Context::default();
        let mut app = Tenka::new(&eframe::CreationContext::_new_kittest(context));
        assert_eq!(app.output_dialog_directory(), None);
        app.add_inputs(
            ["/test/first/a.jpg", "/test/second/b.png"]
                .map(|path| InputFile::from(PathBuf::from(path))),
        );
        assert_eq!(
            app.output_dialog_directory(),
            Some(Path::new("/test/first"))
        );
        app.queue.remove(0);
        assert_eq!(
            app.output_dialog_directory(),
            Some(Path::new("/test/second"))
        );
        app.folder = Some(PathBuf::from("/test/output"));
        assert_eq!(
            app.output_dialog_directory(),
            Some(Path::new("/test/output"))
        );
    }

    #[test]
    fn about_opens_from_the_header_and_hides_window_settings_behind_the_logo() {
        use eframe::App as _;

        let ctx = Context::default();
        let mut app = Tenka::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        app.catalog = Catalog::new("en");
        app.theme = ThemePreference::System;
        let mut render = |events| {
            render_ui(
                &ctx,
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, MAIN_WINDOW_SIZE)),
                    events,
                    ..Default::default()
                },
                |ui| app.ui(ui, &mut eframe::Frame::_new_kittest()),
            )
        };
        let check_toolbar = |frame: &FullOutput, position| {
            let center = MAIN_WINDOW_SIZE.x * 0.5;
            let quality = text_position(frame, "Best").unwrap();
            let format = text_position(frame, "JPEG XL").unwrap();
            let tools = text_position(frame, "Compare").unwrap().x;
            assert!(quality.x > center && format.x > center && quality.y > format.y);
            match position {
                ToolsPosition::Left => assert!(tools < center),
                ToolsPosition::Center => assert!((tools - center).abs() <= 18.0),
                ToolsPosition::Right => {
                    let globe = frame
                        .shapes
                        .iter()
                        .find_map(|shape| match &shape.shape {
                            Shape::Circle(circle) if circle.radius == 8.0 => Some(circle.center.x),
                            _ => None,
                        })
                        .unwrap();
                    assert!(tools > center && tools < globe && globe - tools < 150.0);
                }
            }
        };
        let main = render(Vec::new());
        assert!(text_position(&main, app_title(false)).is_some());
        check_toolbar(&main, ToolsPosition::Right);
        let drop_here = text_position(&main, "Drop files or folders here").unwrap();
        let add_files = text_position(&main, "Add files").unwrap();
        let center_x = (MAIN_WINDOW_SIZE.x - workspace::SIDEBAR_WIDTH) * 0.5;
        assert!((drop_here.x - center_x).abs() < 2.0);
        assert!(add_files.y > drop_here.y && add_files.y < MAIN_WINDOW_SIZE.y - 35.0);
        let info = main
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Circle(circle) if circle.radius == 7.0 => Some(circle.center),
                _ => None,
            })
            .unwrap();
        assert!((MAIN_WINDOW_SIZE.x - 175.0..MAIN_WINDOW_SIZE.x - 128.0).contains(&info.x));
        render(click(info));
        for _ in 0..3 {
            render(Vec::new());
        }
        let about = render(Vec::new());
        for label in [
            "Repository",
            "GitHub",
            "License",
            app_version(),
            if STABLE {
                "Check for updates"
            } else {
                "Dev builds"
            },
            "Component",
            "Upstream",
            "Integration details",
            "libjxl/libjxl",
        ] {
            assert!(text_position(&about, label).is_some(), "{label}");
        }
        assert!(text_position(&about, "About").is_none());

        let logo = about
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Rect(rect) if rect.brush.is_some() && rect.rect.width() > 60.0 => {
                    Some(rect.rect.center())
                }
                _ => None,
            })
            .unwrap();
        for _ in 0..4 {
            render(click(logo));
            assert!(text_position(&render(Vec::new()), "Secret menu").is_none());
        }
        render(click(logo));
        render(Vec::new());
        let settings = render(Vec::new());
        for label in [
            "Secret menu",
            "Width",
            "Height",
            "1080",
            "720",
            "Use uppercase app title",
            "Center Compare",
            "Compare on the left",
            "Reset",
        ] {
            assert!(text_position(&settings, label).is_some(), "{label}");
        }
        assert!(text_position(&settings, "Quality and format on the left").is_none());
        for (option, position) in [
            ("Center Compare", ToolsPosition::Center),
            ("Compare on the left", ToolsPosition::Left),
            ("Compare on the left", ToolsPosition::Right),
            ("Compare on the left", ToolsPosition::Left),
            ("Center Compare", ToolsPosition::Center),
            ("Center Compare", ToolsPosition::Right),
            ("Compare on the left", ToolsPosition::Left),
        ] {
            let frame = render(Vec::new());
            render(click(text_position(&frame, option).unwrap()));
            check_toolbar(&render(Vec::new()), position);
        }
        render(click(text_position(&settings, "1080").unwrap()));
        render(Vec::new());
        render(vec![InputEvent::Text("1040".into())]);
        let resized = render(vec![InputEvent::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        assert!(resized.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .iter()
            .any(|command| matches!(command, egui::ViewportCommand::InnerSize(size) if *size == egui::vec2(1040.0, 720.0))));

        let unlock = text_position(&render(Vec::new()), "Unlock window resizing").unwrap();
        let output = render(click(unlock));
        assert!(
            output.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .iter()
                .any(|command| matches!(command, egui::ViewportCommand::Resizable(true)))
        );

        let title_toggle = text_position(&render(Vec::new()), "Use uppercase app title").unwrap();
        let output = render(click(title_toggle));
        assert!(output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .iter()
            .any(|command| matches!(command, egui::ViewportCommand::Title(title) if title == app_title(true))));

        let reset = text_position(&render(Vec::new()), "Reset").unwrap();
        let output = render(click(reset));
        let commands = &output.viewport_output[&egui::ViewportId::ROOT].commands;
        assert!(
            commands
                .iter()
                .any(|command| matches!(command, egui::ViewportCommand::Resizable(false)))
        );
        assert!(commands.iter().any(|command| matches!(command, egui::ViewportCommand::InnerSize(size) if *size == MAIN_WINDOW_SIZE)));
        assert!(commands.iter().any(
            |command| matches!(command, egui::ViewportCommand::Title(title) if title == app_title(false))
        ));

        check_toolbar(&render(Vec::new()), ToolsPosition::Right);

        render(click(Pos2::new(10.0, 10.0)));
        assert!(text_position(&render(Vec::new()), "Secret menu").is_some());
        let title_toggle = text_position(&render(Vec::new()), "Use uppercase app title").unwrap();
        render(click(title_toggle));
        render(vec![InputEvent::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        let about = render(Vec::new());
        assert!(text_position(&about, "Repository").is_some());
        assert!(text_position(&about, app_title(true)).is_some());
    }

    #[test]
    fn the_add_menu_and_dropping_a_folder_work_in_the_conversion_window() {
        use eframe::App as _;

        #[derive(Debug)]
        struct FolderDrop(PathBuf);

        impl egui::DroppedFile for FolderDrop {
            fn path(&self) -> &Path {
                &self.0
            }

            fn bytes(&self) -> Result<Vec<u8>, String> {
                Err("This drop is a folder".into())
            }
        }

        let ctx = Context::default();
        let mut app = Tenka::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        app.catalog = Catalog::new("en");
        let render = |app: &mut Tenka, events, dropped_files| {
            render_ui(
                &ctx,
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, MAIN_WINDOW_SIZE)),
                    events,
                    dropped_files,
                    ..Default::default()
                },
                |ui| app.ui(ui, &mut eframe::Frame::_new_kittest()),
            )
        };

        let empty = render(&mut app, Vec::new(), Vec::new());
        let add = text_position(&empty, "Add").unwrap();
        render(&mut app, click(add), Vec::new());
        let menu = render(&mut app, Vec::new(), Vec::new());
        assert!(text_position(&menu, "Add files").is_some());
        assert!(text_position(&menu, "Add folder").is_some());

        let folder = tempfile::tempdir().unwrap();
        let input = folder.path().join("nested/image.png");
        std::fs::create_dir(input.parent().unwrap()).unwrap();
        std::fs::write(&input, []).unwrap();
        render(
            &mut app,
            Vec::new(),
            vec![Arc::new(FolderDrop(folder.path().to_owned()))],
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while app.queue.is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
            render(&mut app, Vec::new(), Vec::new());
        }
        assert_eq!(app.queue.len(), 1);
        assert_eq!(app.queue[0].input.path, input);
    }

    #[test]
    fn settings_work_in_both_languages_at_small_and_large_window_sizes() {
        for (language, theme, size) in [
            ("en", ThemePreference::Dark, MAIN_WINDOW_SIZE),
            ("ru", ThemePreference::Light, window_size::MIN_SIZE),
        ] {
            let ctx = Context::default();
            let mut app = Tenka::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
            app.catalog = Catalog::new(language);
            app.folder = Some(PathBuf::from("a-long-directory-name-".repeat(12)));
            app.add_inputs([InputFile::from(PathBuf::from(
                "a-long-file-name-".repeat(20),
            ))]);
            ctx.set_theme(theme);
            let render = |app: &mut Tenka, events, size| {
                render_ui(
                    &ctx,
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                        events,
                        ..Default::default()
                    },
                    |ui| app.show_convert(ui),
                )
            };
            let out = render(&mut app, vec![], size);
            let webp = text_position(&out, "WebP").unwrap();
            let cheap = text_position(&out, "Cheap").unwrap();
            let go = text_position(&out, app.label(22)).unwrap();
            assert!(webp.y < cheap.y && cheap.y < go.y && go.y < size.y);
            render(&mut app, click(webp), size);
            render(&mut app, click(cheap), size);
            assert_eq!(app.format, OutputFormat::Webp);
            assert_eq!(app.mode, OptimizationMode::Cheap);
            let out = render(&mut app, vec![], size);
            let clear = text_position(&out, app.label(23)).unwrap();
            render(&mut app, click(clear), size);
            assert!(app.queue.is_empty() && app.folder.is_none());
            let zoomed = render(&mut app, vec![], egui::vec2(630.0, 400.0));
            assert!(text_position(&zoomed, app.label(267)).is_some());
        }
    }

    #[test]
    fn queue_menu_exposes_both_files_and_removal() {
        let ctx = Context::default();
        let mut app = Tenka::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        app.queue.push(QueueEntry {
            input: InputFile::from(PathBuf::from("source.jpg")),
            size: Arc::new(OnceLock::new()),
            status: Status::Done(Ok(Some(Conversion {
                path: PathBuf::from("source.jxl"),
                can_compare: true,
                source_bytes: 2048,
                bytes: 1024,
            }))),
        });
        app.catalog = Catalog::new("en");
        let mut render = |events| {
            render_ui(
                &ctx,
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, MAIN_WINDOW_SIZE)),
                    events,
                    ..Default::default()
                },
                |ui| app.show_convert(ui),
            )
        };
        let initial = render(vec![]);
        for text in ["source.jpg", "2.0 KiB", "1.0 KiB", "−50%"] {
            assert!(text_position(&initial, text).is_some(), "{text}");
        }
        let more = initial
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Circle(circle)
                    if circle.radius == 1.4
                        && circle.center.x > 600.0
                        && circle.center.y > 150.0 =>
                {
                    Some(circle.center)
                }
                _ => None,
            })
            .unwrap();
        render(click(more));
        let menu = render(vec![]);
        for text in [
            "Original details",
            "Show original in folder",
            "Result details",
            "Show result in folder",
        ] {
            assert!(text_position(&menu, text).is_some(), "{text}");
        }
        render(click(text_position(&menu, "Remove from list").unwrap()));
        assert!(app.queue.is_empty());
    }

    #[test]
    fn clicking_an_error_scrolls_to_its_row_in_the_queue() {
        let ctx = Context::default();
        let mut app = Tenka::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        app.catalog = Catalog::new("en");
        app.queue = (0..32)
            .map(|index| QueueEntry {
                input: InputFile::from(PathBuf::from(format!("image-{index}.jpg"))),
                size: Arc::new(OnceLock::new()),
                status: if index == 31 {
                    Status::Done(Err(Failure {
                        label: 51,
                        detail: String::new(),
                    }))
                } else {
                    Status::Pending
                },
            })
            .collect();
        app.reindex();
        let mut render = |events| {
            render_ui(
                &ctx,
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, MAIN_WINDOW_SIZE)),
                    events,
                    ..Default::default()
                },
                |ui| {
                    app.show_convert(ui);
                },
            )
        };
        let initial = render(Vec::new());
        assert!(text_position(&initial, "image-31.jpg").is_none());
        let toggle = initial
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Circle(circle) if circle.radius == 9.0 => Some(circle.center),
                _ => None,
            })
            .unwrap();
        render(click(toggle));
        let popup = render(Vec::new());
        let error = text_position(&popup, "[E51] Image exceeds input limits").unwrap();
        render(click(error));
        let queue = render(Vec::new());
        assert!(text_position(&queue, "Conversion errors").is_none());
        assert!(text_position(&queue, "image-31.jpg").is_some());
    }

    #[test]
    fn skipped_queue_row_shows_the_status_in_both_languages() {
        let ctx = Context::default();
        let mut app = Tenka::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        app.add_inputs([InputFile::from(PathBuf::from("small.jpg"))]);
        app.queue[0].status = Status::Done(Ok(None));
        app.reindex();
        for (language, skipped) in [("en", "Skipped"), ("ru", "Пропущено")] {
            app.catalog = Catalog::new(language);
            let queue = render_ui(
                &ctx,
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, MAIN_WINDOW_SIZE)),
                    ..Default::default()
                },
                |ui| app.show_convert(ui),
            );
            assert!(text_position(&queue, skipped).is_some(), "{language}");
        }
    }

    #[test]
    fn completion_after_resume_counts_only_this_batch_and_reuses_the_error_panel() {
        let ctx = Context::default();
        let mut app = Tenka::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        app.catalog = Catalog::new("en");
        app.add_inputs(
            ["old.jpg", "saved.jpg", "skipped.jpg", "failed.jpg"]
                .map(|name| InputFile::from(PathBuf::from(name))),
        );
        let output = || Conversion {
            path: PathBuf::from("/results/saved.jxl"),
            can_compare: true,
            source_bytes: 2048,
            bytes: 1024,
        };
        app.queue[0].status = Status::Done(Ok(Some(output())));
        app.reindex();
        let timing = estimate::Timing {
            bytes: 2048,
            pixels: 16,
            read: Duration::ZERO,
            processing: Duration::ZERO,
        };
        let send_batch = |app: &mut Tenka, events, cancelled| {
            let (send, receive) = std::sync::mpsc::channel();
            let events: Vec<Event> = events;
            for event in events {
                send.send(event).unwrap();
            }
            app.worker = Some(Batch {
                events: receive,
                cancelled: Arc::new(AtomicBool::new(cancelled)),
                queue_end: app.queue.len(),
                estimate: Estimate::default(),
                started: Instant::now(),
                current: None,
                eta: None,
            });
            app.poll_worker();
        };

        send_batch(
            &mut app,
            vec![
                Event::Converted(
                    1,
                    Ok(jobs::CompletedConversion {
                        output: Some(output()),
                        timing,
                    }),
                ),
                Event::Started(2),
                Event::Interrupted(2),
                Event::Finished(Duration::from_secs(60)),
            ],
            true,
        );
        assert!(app.completed_summary.is_none());
        send_batch(
            &mut app,
            vec![
                Event::Converted(
                    2,
                    Ok(jobs::CompletedConversion {
                        output: None,
                        timing,
                    }),
                ),
                Event::Converted(
                    3,
                    Err(Failure {
                        label: 51,
                        detail: String::new(),
                    }),
                ),
                Event::Finished(Duration::from_secs(5)),
            ],
            false,
        );
        let summary = app.completed_summary.as_ref().unwrap();
        assert_eq!(summary.attempted(), 3);
        assert_eq!(app.saved_bytes, 2048);
        assert_eq!(summary.converted, 1);
        assert_eq!(summary.folder(), Some(Path::new("/results")));

        let mut render = |events| {
            render_ui(
                &ctx,
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, MAIN_WINDOW_SIZE)),
                    events,
                    ..Default::default()
                },
                |ui| {
                    app.show_convert(ui);
                    app.show_completion(ui.ctx());
                },
            )
        };
        render(Vec::new());
        let modal = render(Vec::new());
        for label in [
            "Done",
            "Files",
            "Sizes",
            "Saved",
            "Time",
            "3",
            "1",
            "2.0 KiB",
            "1.0 KiB",
            "1.0 KiB (50%)",
            "1 min 5 s",
            "Skipped",
        ] {
            assert!(text_position(&modal, label).is_some(), "{label}");
        }
        let center = MAIN_WINDOW_SIZE.x * 0.5;
        let folder = text_position(&modal, "Folder").unwrap();
        let heading = text_position(&modal, "Done").unwrap();
        assert!((folder.x - center).abs() < 2.0);
        assert!((heading.x - center).abs() < 2.0);
        let stats = text_position(&modal, "Sizes").unwrap();
        let table = modal
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Rect(rect)
                    if rect.fill == egui::Color32::TRANSPARENT
                        && !rect.stroke.is_empty()
                        && rect.rect.contains(stats) =>
                {
                    Some(rect.rect)
                }
                _ => None,
            })
            .unwrap();
        assert!((table.center().x - center).abs() < 2.0, "{table:?}");
        let first = text_position(&modal, "Files").unwrap();
        let first_row_height = stats.y - first.y;
        assert!((first.y - table.top() - first_row_height * 0.5).abs() < 2.0);
        assert!(modal.shapes.iter().any(|shape| {
            matches!(shape.shape, Shape::LineSegment { points: [a, b], .. }
                if a.x == b.x && (a.y - table.top()).abs() < 1.0
                    && (b.y - table.bottom()).abs() < 1.0)
        }));
        let button = modal
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Rect(rect) if rect.rect.width() < 100.0 && rect.rect.contains(folder) => {
                    Some(rect.rect)
                }
                _ => None,
            })
            .unwrap();
        assert!(!modal.shapes.iter().any(|shape| {
            matches!(shape.shape, Shape::LineSegment { points: [a, b], .. }
                if a.y == b.y && a.y > table.bottom()
                    && a.y < button.top() && b.x - a.x > 300.0 && a.x >= table.left() - 15.0 && b.x <= table.right() + 15.0)
        }));
        let arrow_shafts = modal
            .shapes
            .iter()
            .filter(|shape| {
                matches!(shape.shape, Shape::LineSegment { points: [a, b], .. }
                    if table.contains(a) && a.y == b.y && (b.x - a.x - 10.0).abs() < 0.1)
            })
            .count();
        assert_eq!(arrow_shafts, 2);
        render(click(
            text_position(&modal, "Conversion errors · 1").unwrap(),
        ));
        render(Vec::new());
        let popup = render(Vec::new());
        assert!(text_position(&popup, "Done").is_none());
        assert!(text_position(&popup, "[E51] Image exceeds input limits").is_some());
    }

    #[test]
    fn completion_cross_in_the_top_right_dismisses_the_dialog() {
        let ctx = Context::default();
        let mut app = Tenka::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        app.catalog = Catalog::new("en");
        app.completed_summary = Some(Summary::default());
        let mut render = |events| {
            render_ui(
                &ctx,
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, MAIN_WINDOW_SIZE)),
                    events,
                    ..Default::default()
                },
                |ui| app.show_completion(ui.ctx()),
            )
        };

        render(Vec::new());
        let modal = render(Vec::new());
        let heading = text_position(&modal, "Done").unwrap();
        let cross = modal
            .shapes
            .iter()
            .find_map(|shape| match shape.shape {
                Shape::LineSegment { points: [a, b], .. }
                    if b.x - a.x == 9.0 && b.y - a.y == 9.0 =>
                {
                    Some(a.lerp(b, 0.5))
                }
                _ => None,
            })
            .unwrap();
        assert!(cross.x > heading.x && cross.x > MAIN_WINDOW_SIZE.x / 2.0 + 150.0);
        assert!((cross.y - heading.y).abs() < 3.0);
        assert!(text_position(&modal, "Folder").is_none());
        render(click(cross));
        assert!(app.completed_summary.is_none());
    }

    #[test]
    fn failed_worker_updates_totals_and_retry_is_available_in_both_languages() {
        for (locale, label, theme, scale) in [
            ("ru", "Повторить", egui::ThemePreference::Dark, 1.5),
            ("en", "Retry failed", egui::ThemePreference::Light, 1.0),
        ] {
            let ctx = Context::default();
            let mut app = Tenka::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
            app.catalog = Catalog::new(locale);
            ctx.set_theme(theme);
            ctx.set_pixels_per_point(scale);
            app.add_inputs([InputFile::from(PathBuf::from("failed.jpg"))]);
            let (send, events) = std::sync::mpsc::channel();
            send.send(Event::Started(0)).unwrap();
            drop(send);
            app.worker = Some(Batch {
                events,
                queue_end: 1,
                cancelled: Arc::new(AtomicBool::new(false)),
                estimate: Estimate::default(),
                started: Instant::now() - Duration::from_secs(2),
                current: None,
                eta: None,
            });
            app.poll_worker();
            let summary = app.completed_summary.take().unwrap();
            assert!(summary.elapsed >= Duration::from_secs(2));
            assert_eq!(summary.errors, 1);
            assert_eq!(app.pending_count(), 0);
            let mut render = |events| {
                render_ui(
                    &ctx,
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, MAIN_WINDOW_SIZE)),
                        events,
                        ..Default::default()
                    },
                    |ui| app.show_convert(ui),
                )
            };
            render(Vec::new());
            let frame = render(Vec::new());
            assert!(text_position(&frame, label).is_some());
        }
    }

    #[test]
    fn display_fallback_keeps_names_distinct_without_changing_copied_paths() {
        let ctx = Context::default();
        let paths = ["/Фото/東京.png", "/Фото/图片.png", "/Фото/写真.png"].map(Path::new);
        render_ui(&ctx, RawInput::default(), |ui| {
            let names = paths.map(|p| display_name(ui, p));
            assert_ne!(names[0], names[1]);
            assert_ne!(names[1], names[2]);
            for (name, path) in names.iter().zip(paths) {
                assert!(display_path(ui, path).ends_with(name));
                assert!(
                    ui.fonts_mut(|fonts| fonts.has_glyphs(&egui::FontId::proportional(14.0), name))
                );
            }
            assert_eq!(path_label(paths[0]), "/Фото/東京.png");
        });
    }

    #[test]
    fn nested_destination_can_be_changed_both_before_and_after_import() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let nested = root.join("2024");
        std::fs::create_dir(&nested).unwrap();
        for name in ["2024/a.png", "2024/b.png", "other.png"] {
            std::fs::write(root.join(name), []).unwrap();
        }
        for preselect in [true, false] {
            let context = Context::default();
            let mut app = Tenka::new(&eframe::CreationContext::_new_kittest(context.clone()));
            let (send, receive) = jobs::input_scanner(&context);
            send.send(ScanRequest::Add(vec![root.to_owned()])).unwrap();
            app.folder = preselect.then(|| nested.clone());
            app.apply_scan(receive.recv_timeout(Duration::from_secs(3)).unwrap());
            if !preselect {
                assert_eq!(app.pending, 3);
                app.folder = Some(nested.clone());
                app.exclude_output();
            }
            assert_eq!((app.pending, app.excluded), (1, 2));
            let index = app
                .queue
                .iter()
                .position(|row| row.input.path.ends_with("a.png"))
                .unwrap();
            app.remove_entry(index);
            app.folder = Some(root.with_file_name("outside"));
            app.exclude_output();
            assert_eq!((app.pending, app.excluded), (2, 0));
            assert!(
                app.queue
                    .iter()
                    .all(|row| !row.input.path.ends_with("a.png"))
            );
        }
    }

    #[test]
    fn folder_failure_persists_through_completion_and_retries_only_the_failed_branch() {
        let ctx = Context::default();
        let mut app = Tenka::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        app.catalog = Catalog::new("ru");
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let nested = root.join("Фото");
        let input = root.join("a.png");
        std::fs::write(&input, []).unwrap();
        app.apply_scan(ScannedInputs {
            files: vec![InputFile::from(input)],
            roots: vec![root.into()],
            failures: vec![jobs::ScanFailure {
                input: InputFile::from(nested.clone()),
                root: root.into(),
                error: Failure {
                    label: 235,
                    detail: "details".into(),
                },
            }],
            retry: false,
        });
        app.folder = Some(root.with_file_name("outside"));
        app.exclude_output();
        assert_eq!((app.pending, app.errors), (1, 1));
        app.queue[0].status = Status::Done(Ok(None));
        app.batch_summary.record(&Ok(None));
        app.reindex();
        app.finish_summary();
        let mut render = || {
            render_ui(&ctx, RawInput::default(), |ui| {
                app.show_completion(ui.ctx())
            })
        };
        render();
        let frame = render();
        assert!(text_position(&frame, &format!("{} · 1", app.label(124))).is_some());
        app.completed_summary = None;
        std::fs::create_dir(&nested).unwrap();
        std::fs::write(nested.join("recovered.png"), []).unwrap();
        std::fs::write(root.join("unrelated.png"), []).unwrap();
        app.retry_failures(&ctx);
        let scanned = app
            .scanned_inputs
            .recv_timeout(Duration::from_secs(3))
            .unwrap();
        assert!(scanned.retry);
        app.apply_scan(scanned);
        assert_eq!((app.pending, app.errors), (1, 0));
        assert_eq!(app.queue.len(), 2);
        assert_eq!(app.queue[1].input.path, nested.join("recovered.png"));
    }

    #[test]
    fn removing_failed_row_retains_attempt_count_without_empty_errors_button() {
        let ctx = Context::default();
        let mut app = Tenka::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
        app.add_inputs(["a.png", "b.png"].map(|name| InputFile::from(PathBuf::from(name))));
        let failed = Err(Failure {
            label: 59,
            detail: String::new(),
        });
        app.batch_summary.record(&failed);
        app.queue[0].status = Status::Done(failed);
        app.remove_entry(0);
        app.queue[0].status = Status::Done(Ok(None));
        app.batch_summary.record(&Ok(None));
        app.reindex();
        app.finish_summary();
        assert_eq!(app.completed_summary.as_ref().unwrap().attempted(), 2);
        let mut render = || {
            render_ui(&ctx, RawInput::default(), |ui| {
                app.show_completion(ui.ctx())
            })
        };
        render();
        let frame = render();
        assert!(text_position(&frame, app.label(135)).is_some());
        assert!(text_position(&frame, &format!("{} · 1", app.label(124))).is_none());
    }

    #[test]
    fn estimate_counts_the_running_file_and_subtracts_elapsed_time() {
        let ctx = Context::default();
        let mut app = Tenka::new(&eframe::CreationContext::_new_kittest(ctx));
        app.add_inputs([InputFile::from(PathBuf::from("large.jpg"))]);
        app.queue[0].status = Status::Running;
        let mut batch = Batch {
            events: std::sync::mpsc::channel().1,
            queue_end: 1,
            cancelled: Arc::new(AtomicBool::new(false)),
            estimate: Estimate::default(),
            started: Instant::now(),
            current: Some(Instant::now() - Duration::from_secs(3)),
            eta: Some((Instant::now(), 10)),
        };
        assert_eq!(app.pending_count(), 1);
        assert!(batch.estimate_seconds(&app.queue).unwrap() <= 7);
    }
}
