//! Find in Files, folder panel, find panel and Go To dialogs.

use super::*;

/// Replace in Files request captured when the confirmation dialog opens.
#[derive(Clone)]
pub(super) struct FifReplaceRequest {
    pub(super) pattern: String,
    pub(super) replacement: String,
    pub(super) directory: String,
    pub(super) filter_spec: String,
    pub(super) opts: npp_core::SearchOptions,
    pub(super) use_projects: bool,
}

fn normalize_fs_path(path: &std::path::Path) -> PathBuf {
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()))
}

/// Apply Finder's `purgeBeforeEverySearch` policy to completed results:
/// replace the list when purging, otherwise append like Notepad++'s Finder.
fn merge_fif_results(
    existing: &mut Vec<npp_core::FileMatch>,
    incoming: Vec<npp_core::FileMatch>,
    purge: bool,
) {
    if purge {
        *existing = incoming;
    } else {
        existing.extend(incoming);
    }
}

fn directory_is_usable(path: &str) -> bool {
    let path = std::path::Path::new(path);
    path.is_dir() && std::fs::read_dir(path).is_ok()
}

impl NotepadApp {
    fn project_search_active(&self) -> bool {
        self.fif_project_panels.iter().any(|selected| *selected)
    }

    fn collect_fif_project_files(
        &mut self,
        filters: &npp_core::FileFilter,
        walk: npp_core::WalkOptions,
        cx: &mut Context<Self>,
    ) -> Vec<PathBuf> {
        let mut files = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for index in 0..3 {
            if !self.fif_project_panels[index] {
                continue;
            }
            self.ensure_project_panel_loaded(index, cx);
            let workspace_file = self.project_panels[index].path.clone();
            let matched = self.project_panels[index].workspace.files_matching_with(
                filters,
                workspace_file.as_deref(),
                walk,
            );
            for file in matched {
                let key = normalize_fs_path(&file);
                if seen.insert(key) {
                    files.push(file);
                }
            }
        }
        files
    }

    /// Run Find in Files over the entered folder, in the background so the UI
    /// stays responsive (a spinner is shown while it runs).
    pub(super) fn do_find_in_files(&mut self, cx: &mut Context<Self>) {
        if self.fif_running {
            self.fif_status = self.loc.get("fif.busy").to_string();
            cx.notify();
            return;
        }
        let pattern = self.fif_pattern_input.read(cx).value().to_string();
        let dir = self.fif_dir_input.read(cx).value().trim().to_string();
        let filter_spec = self.fif_filter_input.read(cx).value().to_string();
        let use_projects = self.project_search_active();
        if pattern.trim().is_empty() {
            self.fif_status = self.loc.get("fif.need_pattern").to_string();
            cx.notify();
            return;
        }
        if !use_projects && dir.is_empty() {
            self.fif_status = self.loc.get("fif.need_pattern_folder").to_string();
            cx.notify();
            return;
        }
        if !use_projects && !directory_is_usable(&dir) {
            self.fif_status = loc_format(self.loc.get("fif.folder_not_found"), &[&dir]);
            cx.notify();
            return;
        }
        let filters = npp_core::FileFilter::parse(&filter_spec);
        let walk = npp_core::WalkOptions {
            recursive: self.fif_recursive,
            include_hidden: self.fif_include_hidden,
        };
        let project_files = if use_projects {
            let files = self.collect_fif_project_files(&filters, walk, cx);
            if files.is_empty() {
                self.fif_status = self.loc.get("fif.no_project_files").to_string();
                cx.notify();
                return;
            }
            files
        } else {
            Vec::new()
        };
        let project_set: Option<std::collections::HashSet<PathBuf>> = use_projects.then(|| {
            project_files
                .iter()
                .map(|path| normalize_fs_path(path))
                .collect()
        });
        self.config.push_find_history(&pattern);
        let _ = self.config.save();
        let opts = self.current_options(Direction::Forward);
        let purge_results = self.config.fif_purge_before_every_search;
        self.fif_running = true;
        self.fif_status = self.loc.get("fif.searching").to_string();
        if purge_results {
            self.fif_results.clear();
        }
        self.fif_generation = self.fif_generation.wrapping_add(1);
        let generation = self.fif_generation;
        cx.notify();
        let pattern_for_fif = pattern.clone();
        let opts_for_fif = opts.clone();
        let filters_for_fif = filters.clone();
        let walk_for_fif = walk;
        let purge_for_fif = purge_results;
        let root_for_update = if use_projects {
            PathBuf::new()
        } else {
            std::fs::canonicalize(&dir).unwrap_or_else(|_| {
                std::path::absolute(&dir).unwrap_or_else(|_| std::path::PathBuf::from(&dir))
            })
        };
        let use_projects_for_bg = use_projects;
        let project_files_for_bg = project_files;
        cx.spawn(async move |this, cx| {
            let matches = cx
                .background_executor()
                .spawn(async move {
                    if use_projects_for_bg {
                        npp_core::find_in_files_list(
                            &project_files_for_bg,
                            &pattern_for_fif,
                            &opts_for_fif,
                            2000,
                            500,
                        )
                    } else {
                        npp_core::find_in_files_filtered_with_options(
                            std::path::Path::new(&dir),
                            &pattern_for_fif,
                            &opts_for_fif,
                            &filters_for_fif,
                            walk_for_fif,
                            2000,
                            500,
                        )
                    }
                })
                .await;
            this.update(cx, |this, cx| {
                if this.fif_generation != generation {
                    return;
                }
                let mut matches = match matches {
                    Ok(matches) => matches,
                    Err(err) => {
                        this.fif_status =
                            loc_format(this.loc.get("fif.search_failed"), &[&err.to_string()]);
                        this.fif_running = false;
                        cx.notify();
                        return;
                    }
                };
                if !this.config.fif_prefer_disk {
                    let normalize = |path: &std::path::Path| {
                        std::fs::canonicalize(path).unwrap_or_else(|_| {
                            std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
                        })
                    };
                    let open_tabs: Vec<(std::path::PathBuf, String)> = this
                        .tabs
                        .iter()
                        .filter_map(|tab| {
                            let view = tab.view.read(cx);
                            if !view.state.is_dirty() {
                                return None;
                            }
                            let path = normalize(view.state.path()?);
                            let in_scope = if let Some(targets) = &project_set {
                                targets.contains(&path)
                            } else {
                                let relative =
                                    path.strip_prefix(&root_for_update).ok()?.to_path_buf();
                                filters.allows_relative_path(&relative)
                                    && walk.allows_relative_path(&relative)
                            };
                            in_scope.then(|| (path, view.state.text()))
                        })
                        .collect();
                    if !open_tabs.is_empty() {
                        matches.retain(|item| {
                            let disk_path = normalize(&item.path);
                            !open_tabs.iter().any(|(path, _)| path == &disk_path)
                        });
                        let mut buffer_matches = Vec::new();
                        let mut buffer_error = None;
                        'lines: for (path, text) in open_tabs {
                            for (index, line) in text.lines().enumerate() {
                                match npp_core::find::find_all(line, &pattern, &opts, None) {
                                    Ok(found) if !found.is_empty() => {
                                        buffer_matches.push(npp_core::FileMatch {
                                            path: path.clone(),
                                            line: index,
                                            text: line.trim_end().chars().take(200).collect(),
                                        });
                                    }
                                    Ok(_) => {}
                                    Err(err) => {
                                        buffer_error = Some(err);
                                        break 'lines;
                                    }
                                }
                            }
                        }
                        if let Some(err) = buffer_error {
                            this.fif_status =
                                loc_format(this.loc.get("fif.search_failed"), &[&err.to_string()]);
                            this.fif_running = false;
                            cx.notify();
                            return;
                        }
                        matches.truncate(500usize.saturating_sub(buffer_matches.len()));
                        matches.extend(buffer_matches);
                        matches.sort_by(|a, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)));
                        matches.truncate(500);
                    }
                }
                if this.config.find_show_once_per_found_line {
                    let mut seen = std::collections::HashSet::new();
                    matches.retain(|item| seen.insert((item.path.clone(), item.line)));
                }
                merge_fif_results(&mut this.fif_results, matches, purge_for_fif);
                this.fif_status = loc_format(
                    this.loc.get("fif.matches"),
                    &[&this.fif_results.len().to_string()],
                );
                this.fif_running = false;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Append the rows of `dir` to `out` (recursive, depth-limited).
    #[allow(clippy::only_used_in_recursion)]
    pub(super) fn folder_rows(
        &self,
        dir: &std::path::Path,
        depth: usize,
        out: &mut Vec<gpui::AnyElement>,
        cx: &mut Context<Self>,
    ) {
        if depth > 8 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort_by(|a, b| {
            let key = |p: &PathBuf| {
                (
                    !p.is_dir(),
                    p.file_name()
                        .map(|n| n.to_string_lossy().to_lowercase())
                        .unwrap_or_default(),
                )
            };
            key(a).cmp(&key(b))
        });
        for path in paths {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if name.starts_with('.') {
                continue;
            }
            let is_dir = path.is_dir();
            let expanded = self.folder_expanded.contains(&path);
            let marker = if is_dir {
                if expanded { "▾ " } else { "▸ " }
            } else {
                "   "
            };
            let p = path.clone();
            out.push(
                div()
                    .id(gpui::SharedString::from(format!("ft-{}", path.display())))
                    .flex()
                    .items_center()
                    .pl(px(4.0 + depth as f32 * 12.0))
                    .pr(px(6.0))
                    .py(px(1.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::hover_bg())))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        if p.is_dir() {
                            if !this.folder_expanded.remove(&p) {
                                this.folder_expanded.insert(p.clone());
                            }
                            cx.notify();
                        } else {
                            this.open_path(p.clone(), cx);
                            this.focus_active(window, cx);
                        }
                    }))
                    .child(format!("{marker}{name}"))
                    .into_any_element(),
            );
            if is_dir && expanded {
                self.folder_rows(&path, depth + 1, out, cx);
            }
        }
    }

    pub(super) fn render_folder_panel(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let mut rows: Vec<gpui::AnyElement> = Vec::new();
        if let Some(root) = self.folder_root.clone() {
            let title = root
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| root.display().to_string());
            rows.push(
                div()
                    .px(px(6.0))
                    .py(px(2.0))
                    .text_color(rgb(theme::text_muted()))
                    .child(title)
                    .into_any_element(),
            );
            self.folder_rows(&root, 0, &mut rows, cx);
        }
        div()
            .w(px(240.0))
            .h_full()
            .overflow_hidden()
            .bg(rgb(theme::panel_bg()))
            .border_r_1()
            .border_color(rgb(theme::chrome_border()))
            .text_sm()
            .text_color(rgb(theme::text()))
            .flex()
            .flex_col()
            .children(rows)
    }

    /// Ask for confirmation before replacing across files (upstream
    /// `replaceInFilesConfirmCheck`).
    pub(super) fn request_replace_in_files(&mut self, cx: &mut Context<Self>) {
        if self.fif_running {
            self.fif_status = self.loc.get("fif.busy").to_string();
            cx.notify();
            return;
        }
        let pattern = self.fif_pattern_input.read(cx).value().to_string();
        let replacement = self.fif_replace_input.read(cx).value().to_string();
        let directory = self.fif_dir_input.read(cx).value().trim().to_string();
        let filter_spec = self.fif_filter_input.read(cx).value().to_string();
        let use_projects = self.project_search_active();
        if pattern.trim().is_empty() {
            self.fif_status = self.loc.get("fif.need_pattern").to_string();
            cx.notify();
            return;
        }
        if !use_projects && directory.is_empty() {
            self.fif_status = self.loc.get("fif.need_pattern_folder").to_string();
            cx.notify();
            return;
        }
        if !use_projects && !directory_is_usable(&directory) {
            self.fif_status = loc_format(self.loc.get("fif.folder_not_found"), &[&directory]);
            cx.notify();
            return;
        }
        self.pending_fif_replace = Some(FifReplaceRequest {
            pattern,
            replacement,
            directory,
            filter_spec,
            opts: self.current_options(Direction::Forward),
            use_projects,
        });
        cx.notify();
    }

    pub(super) fn render_fif_replace_confirm(
        &mut self,
        request: FifReplaceRequest,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let filter_text = if request.filter_spec.trim().is_empty() {
            "*.*".to_string()
        } else {
            request.filter_spec.clone()
        };
        let message = if request.use_projects {
            let panels: Vec<String> = (0..3)
                .filter(|index| self.fif_project_panels[*index])
                .map(|index| (index + 1).to_string())
                .collect();
            format!(
                "{}\n\n{}\n\n{}\n\n{}",
                self.loc.get("fif.replace_confirm_projects"),
                loc_format(
                    self.loc.get("fif.replace_confirm_panels"),
                    &[&panels.join(", ")]
                ),
                self.loc.get("fif.replace_confirm_filetype"),
                filter_text
            )
        } else {
            format!(
                "{}\n\n{}\n\n{}\n\n{}",
                self.loc.get("fif.replace_confirm_dir"),
                request.directory,
                self.loc.get("fif.replace_confirm_filetype"),
                filter_text
            )
        };
        div()
            .id("fif-replace-backdrop")
            .key_context("FifReplaceConfirm")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000066))
            .occlude()
            .child(
                div()
                    .w(px(520.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .p(px(16.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(
                        div()
                            .text_base()
                            .child(self.loc.get("fif.replace_confirm_title").to_string()),
                    )
                    .child(message)
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(dialog_button(
                                self.loc.get("button.cancel").to_string(),
                                "fif-replace-cancel",
                                cx.listener(|this, _: &ClickEvent, _window, cx| {
                                    this.pending_fif_replace = None;
                                    cx.notify();
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.ok").to_string(),
                                "fif-replace-confirm",
                                cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    let Some(request) = this.pending_fif_replace.take() else {
                                        return;
                                    };
                                    this.do_replace_in_files(request, cx);
                                }),
                            )),
                    ),
            )
    }

    /// Replace in Files: open tabs in scope are replaced in memory and saved;
    /// remaining files on disk are processed in the background (upstream
    /// `Notepad_plus::replaceInFilelist`).
    fn do_replace_in_files(&mut self, request: FifReplaceRequest, cx: &mut Context<Self>) {
        let FifReplaceRequest {
            pattern,
            replacement,
            directory,
            filter_spec,
            opts,
            use_projects,
        } = request;
        self.config.push_find_history(&pattern);
        if !replacement.is_empty() {
            self.config.push_replace_history(&replacement);
        }
        let _ = self.config.save();
        if let Err(err) = npp_core::find::replace_all("", &pattern, &replacement, &opts, None) {
            self.fif_status = loc_format(self.loc.get("fif.replace_failed"), &[&err.to_string()]);
            cx.notify();
            return;
        }
        if !use_projects && !directory_is_usable(&directory) {
            self.fif_status = loc_format(self.loc.get("fif.folder_not_found"), &[&directory]);
            cx.notify();
            return;
        }
        let filters = npp_core::FileFilter::parse(&filter_spec);
        let walk = npp_core::WalkOptions {
            recursive: self.fif_recursive,
            include_hidden: self.fif_include_hidden,
        };
        let root = if use_projects {
            PathBuf::new()
        } else {
            normalize_fs_path(std::path::Path::new(&directory))
        };
        let project_files = if use_projects {
            let files = self.collect_fif_project_files(&filters, walk, cx);
            if files.is_empty() {
                self.fif_status = self.loc.get("fif.no_project_files").to_string();
                cx.notify();
                return;
            }
            files
        } else {
            Vec::new()
        };
        let project_set: Option<std::collections::HashSet<PathBuf>> = use_projects.then(|| {
            project_files
                .iter()
                .map(|path| normalize_fs_path(path))
                .collect()
        });
        let mut open_paths: Vec<PathBuf> = Vec::new();
        let mut replaced_open = 0usize;
        let mut changed_open_files = 0usize;
        let mut unwritten_files = 0usize;
        if !self.config.fif_prefer_disk {
            let mut open_candidates: Vec<(usize, PathBuf)> = Vec::new();
            for index in 0..self.tabs.len() {
                let Some(view) = self.tabs.get(index).map(|tab| tab.view.clone()) else {
                    continue;
                };
                let Some(path) = view.read(cx).state.path().map(|p| p.to_path_buf()) else {
                    continue;
                };
                let normalized = normalize_fs_path(&path);
                let in_scope = if let Some(targets) = &project_set {
                    targets.contains(&normalized)
                } else {
                    normalized.strip_prefix(&root).is_ok_and(|relative| {
                        filters.allows_relative_path(relative)
                            && walk.allows_relative_path(relative)
                    })
                };
                if !in_scope {
                    continue;
                }
                open_paths.push(normalized);
                let too_large = std::fs::metadata(&path)
                    .map(|meta| meta.len() > 5 * 1024 * 1024)
                    .unwrap_or(false);
                if too_large || view.read(cx).state.text().contains('\0') {
                    continue;
                }
                if view.read(cx).state.is_read_only() {
                    unwritten_files += 1;
                    continue;
                }
                let (encoding, before_fallback) = {
                    let state = &view.read(cx).state;
                    (state.encoding(), state.would_fallback_to_utf8())
                };
                let replacement_unencodable = encoding.is_code_page()
                    && !npp_core::encoding::can_encode(&replacement, encoding);
                let would_fallback = before_fallback
                    || (replacement_unencodable && {
                        let text = view.read(cx).state.text();
                        match npp_core::find::find_all(&text, &pattern, &opts, None) {
                            Ok(matches) => !matches.is_empty(),
                            Err(err) => {
                                self.fif_status = loc_format(
                                    self.loc.get("fif.replace_failed"),
                                    &[&err.to_string()],
                                );
                                cx.notify();
                                return;
                            }
                        }
                    });
                if would_fallback {
                    unwritten_files += 1;
                    continue;
                }
                open_candidates.push((index, path));
            }
            // Preflight every open tab before modifying any, so a regex
            // runtime error cannot leave a subset of tabs rewritten.
            for &(index, _) in &open_candidates {
                let Some(view) = self.tabs.get(index).map(|tab| tab.view.clone()) else {
                    continue;
                };
                let text = view.read(cx).state.text();
                if let Err(err) =
                    npp_core::find::replace_all(&text, &pattern, &replacement, &opts, None)
                {
                    self.fif_status =
                        loc_format(self.loc.get("fif.replace_failed"), &[&err.to_string()]);
                    cx.notify();
                    return;
                }
            }
            for (index, path) in open_candidates {
                let Some(view) = self.tabs.get(index).map(|tab| tab.view.clone()) else {
                    continue;
                };
                let result = view.update(cx, |view, cx| {
                    let result =
                        view.state
                            .replace_all_in_range(&pattern, &replacement, &opts, None);
                    if matches!(result, Ok(count) if count > 0) {
                        view.after_programmatic_change(cx);
                    }
                    result
                });
                match result {
                    Ok(count) if count > 0 => {
                        replaced_open += count;
                        if self.save_tab_to_path(index, path, cx) {
                            changed_open_files += 1;
                        } else {
                            unwritten_files += 1;
                        }
                    }
                    Ok(_) => {}
                    Err(err) => {
                        self.fif_status =
                            loc_format(self.loc.get("fif.replace_failed"), &[&err.to_string()]);
                        cx.notify();
                        return;
                    }
                }
            }
        }
        self.fif_running = true;
        self.fif_status = self.loc.get("fif.replacing").to_string();
        self.fif_generation = self.fif_generation.wrapping_add(1);
        self.fif_results.clear();
        let generation = self.fif_generation;
        cx.notify();
        let directory_for_search = directory.clone();
        let project_files_for_bg = project_files;
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    if use_projects {
                        npp_core::replace_in_files_list(
                            &project_files_for_bg,
                            &pattern,
                            &replacement,
                            &opts,
                            &open_paths,
                            2000,
                        )
                    } else {
                        npp_core::replace_in_files_filtered_with_options(
                            std::path::Path::new(&directory_for_search),
                            &pattern,
                            &replacement,
                            &opts,
                            &filters,
                            walk,
                            &open_paths,
                            2000,
                        )
                    }
                })
                .await;
            this.update(cx, |this, cx| {
                if this.fif_generation != generation {
                    return;
                }
                this.fif_running = false;
                match outcome {
                    Ok(result) => {
                        let total = replaced_open + result.total;
                        let changed_files = changed_open_files + result.files.len();
                        let failed_files = unwritten_files + result.failed.len();
                        if this.config.fif_prefer_disk && !result.files.is_empty() {
                            let changed: std::collections::HashSet<PathBuf> = result
                                .files
                                .iter()
                                .map(|file| normalize_fs_path(&file.path))
                                .collect();
                            let indices: Vec<usize> = this
                                .tabs
                                .iter()
                                .enumerate()
                                .filter_map(|(index, tab)| {
                                    let view = tab.view.read(cx);
                                    if view.state.is_dirty() || view.state.is_read_only() {
                                        return None;
                                    }
                                    let path = view.state.path()?;
                                    changed.contains(&normalize_fs_path(path)).then_some(index)
                                })
                                .collect();
                            for index in indices {
                                this.reload_tab_from_disk(index, cx);
                            }
                        }
                        let mut message = if total == 1 {
                            this.loc.get("fif.replaced_one").to_string()
                        } else {
                            loc_format(this.loc.get("fif.replaced_many"), &[&total.to_string()])
                        };
                        if failed_files > 0 {
                            message.push_str(&loc_format(
                                this.loc.get("fif.replace_failed_files"),
                                &[&failed_files.to_string()],
                            ));
                        }
                        if result.truncated {
                            message.push_str(this.loc.get("fif.replace_truncated"));
                        }
                        if changed_files > 0 {
                            npp_core::logging::info(
                                "find",
                                format!("replace in files changed {changed_files} file(s)"),
                            );
                        }
                        this.fif_status = message;
                    }
                    Err(err) => {
                        let mut message =
                            loc_format(this.loc.get("fif.replace_failed"), &[&err.to_string()]);
                        if replaced_open > 0 {
                            message.push_str(&loc_format(
                                this.loc.get("fif.replace_failed_open_tabs"),
                                &[&replaced_open.to_string()],
                            ));
                        }
                        this.fif_status = message;
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn render_fif_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let input_box = |input: gpui::Entity<TextInput>| {
            div()
                .flex_1()
                .min_w_0()
                .h(px(text_input::INPUT_HEIGHT))
                .border_1()
                .border_color(rgb(theme::chrome_border()))
                .rounded_md()
                .overflow_hidden()
                .child(input)
        };
        let row = |label: &str, control: gpui::AnyElement| {
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .w(px(64.0))
                        .flex_shrink_0()
                        .text_right()
                        .child(label.to_string()),
                )
                .child(control)
        };
        // Virtualized list: only the visible rows are rendered, so a folder
        // with hundreds of matches stays responsive and scrolls smoothly.
        let results_list = (!self.fif_results.is_empty()).then(|| {
            let count = self.fif_results.len();
            div()
                .id("fif-results")
                .h(px(180.0))
                .overflow_hidden()
                .child(
                    uniform_list(
                        "fif-rows",
                        count,
                        cx.processor(|this, range: std::ops::Range<usize>, _window, cx| {
                            let mut items = Vec::with_capacity(range.end - range.start);
                            for i in range {
                                let Some(m) = this.fif_results.get(i) else {
                                    continue;
                                };
                                let path = m.path.clone();
                                let line = m.line;
                                let label = format!(
                                    "{}:{}: {}",
                                    path.file_name()
                                        .map(|n| n.to_string_lossy().to_string())
                                        .unwrap_or_default(),
                                    line + 1,
                                    m.text
                                );
                                items.push(
                                    crate::components::ListItem::new(("fif-row", i))
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, window, cx| {
                                                this.open_at_line(path.clone(), line + 1, 1, cx);
                                                this.fif_open = false;
                                                this.focus_active(window, cx);
                                                cx.notify();
                                            },
                                        ))
                                        .child(crate::components::Label::new(label).truncate())
                                        .into_any_element(),
                                );
                            }
                            items
                        }),
                    )
                    .w_full()
                    .h_full(),
                )
        });
        let status = self.fif_status.clone();
        let project_keys = ["fif.project1", "fif.project2", "fif.project3"];
        let project_chips: Vec<gpui::AnyElement> = (0..3)
            .map(|index| {
                toggle_chip(
                    self.loc.get(project_keys[index]).to_string(),
                    ("fif-project", index),
                    self.fif_project_panels[index],
                    cx.listener(move |this, _: &ClickEvent, _w, cx| {
                        this.fif_project_panels[index] = !this.fif_project_panels[index];
                        this.config.fif_project_panels = this.fif_project_panels;
                        let _ = this.config.save();
                        if this.fif_project_panels[index] {
                            this.ensure_project_panel_loaded(index, cx);
                        }
                        cx.notify();
                    }),
                )
                .into_any_element()
            })
            .collect();
        div()
            .key_context("FindInFilesPanel")
            .flex()
            .flex_col()
            .gap(px(6.0))
            .px(px(8.0))
            .py(px(6.0))
            .bg(rgb(theme::panel_bg()))
            .border_t_1()
            .border_color(rgb(theme::chrome_border()))
            .text_sm()
            .text_color(rgb(theme::text()))
            .child(row(
                self.loc.get("find.label"),
                input_box(self.fif_pattern_input.clone()).into_any_element(),
            ))
            .child(row(
                self.loc.get("find.replace_label"),
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(6.0))
                    .child(input_box(self.fif_replace_input.clone()))
                    .child(panel_button(
                        self.loc.get("fif.replace").to_string(),
                        "fif-replace",
                        cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.request_replace_in_files(cx);
                        }),
                    ))
                    .into_any_element(),
            ))
            .child(row(
                self.loc.get("fif.filter"),
                input_box(self.fif_filter_input.clone()).into_any_element(),
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .child(div().w(px(64.0)).flex_shrink_0())
                    .child(toggle_chip(
                        self.loc.get("fif.recursive").to_string(),
                        "fif-recursive",
                        self.fif_recursive,
                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                            this.fif_recursive = !this.fif_recursive;
                            this.config.fif_recursive = this.fif_recursive;
                            let _ = this.config.save();
                            cx.notify();
                        }),
                    ))
                    .child(toggle_chip(
                        self.loc.get("fif.include_hidden").to_string(),
                        "fif-hidden",
                        self.fif_include_hidden,
                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                            this.fif_include_hidden = !this.fif_include_hidden;
                            this.config.fif_include_hidden = this.fif_include_hidden;
                            let _ = this.config.save();
                            cx.notify();
                        }),
                    ))
                    .child(toggle_chip(
                        self.loc.get("fif.purge_before_every_search").to_string(),
                        "fif-purge",
                        self.config.fif_purge_before_every_search,
                        cx.listener(|this, _: &ClickEvent, _w, cx| {
                            this.config.fif_purge_before_every_search =
                                !this.config.fif_purge_before_every_search;
                            let _ = this.config.save();
                            cx.notify();
                        }),
                    ))
                    .children(project_chips),
            )
            .child(row(
                self.loc.get("fif.folder"),
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(6.0))
                    .child(input_box(self.fif_dir_input.clone()))
                    .child(panel_button(
                        self.loc.get("fif.find_all").to_string(),
                        "fif-run",
                        cx.listener(|this, _: &ClickEvent, _window, cx| {
                            this.do_find_in_files(cx);
                        }),
                    ))
                    .child(panel_button(
                        self.loc.get("find.close").to_string(),
                        "fif-close",
                        cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.fif_open = false;
                            this.focus_active(window, cx);
                            cx.notify();
                        }),
                    ))
                    .into_any_element(),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .text_color(rgb(theme::text_muted()))
                    .when(self.fif_running, |el| {
                        el.child(crate::components::Spinner::new(px(12.0)))
                    })
                    .child(status),
            )
            .children(results_list)
    }

    pub(super) fn render_find_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let input_box = |input: gpui::Entity<TextInput>| {
            div()
                .flex_1()
                .min_w_0()
                .h(px(text_input::INPUT_HEIGHT))
                .border_1()
                .border_color(rgb(theme::chrome_border()))
                .rounded_md()
                .overflow_hidden()
                .child(input)
        };

        let find_row = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .w(px(64.0))
                    .flex_shrink_0()
                    .text_right()
                    .child(self.loc.get("find.label").to_string()),
            )
            .child(input_box(self.find_input.clone()))
            .child(
                crate::components::Disclosure::new(
                    "find-history",
                    self.history_menu == Some(HistoryKind::Find),
                )
                .tooltip(crate::components::Tooltip::text(
                    self.loc.get("find.history_tooltip"),
                ))
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.history_menu = if this.history_menu == Some(HistoryKind::Find) {
                        None
                    } else {
                        Some(HistoryKind::Find)
                    };
                    cx.notify();
                })),
            )
            .child(panel_button(
                self.loc.get("find.next").to_string(),
                "find-next",
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    let forward = !this.backward;
                    this.do_find(forward, cx);
                }),
            ))
            .child(panel_button(
                self.loc.get("find.prev").to_string(),
                "find-prev",
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    let forward = this.backward;
                    this.do_find(forward, cx);
                }),
            ))
            .child(panel_button(
                self.loc.get("find.count").to_string(),
                "find-count",
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.do_count(cx);
                }),
            ))
            .child(
                div()
                    .min_w(px(48.0))
                    .flex()
                    .items_center()
                    .when_some(self.match_count, |el, n| {
                        el.child(crate::components::CountBadge::new(n))
                    }),
            )
            .child(panel_button(
                self.loc.get("find.mark_all").to_string(),
                "find-mark-all",
                cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.do_mark_all(window, cx);
                }),
            ))
            .child(panel_button(
                self.loc.get("find.clear_marks").to_string(),
                "find-clear-marks",
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.do_clear_marks(cx);
                }),
            ))
            .child(panel_button(
                self.loc.get("find.close").to_string(),
                "find-close",
                cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.on_close_panel(&ClosePanel, window, cx);
                }),
            ));

        let replace_row = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .w(px(64.0))
                    .flex_shrink_0()
                    .text_right()
                    .child(self.loc.get("find.replace_label").to_string()),
            )
            .child(input_box(self.replace_input.clone()))
            .child(
                crate::components::Disclosure::new(
                    "replace-history",
                    self.history_menu == Some(HistoryKind::Replace),
                )
                .tooltip(crate::components::Tooltip::text(
                    self.loc.get("find.replace_history_tooltip"),
                ))
                .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.history_menu = if this.history_menu == Some(HistoryKind::Replace) {
                        None
                    } else {
                        Some(HistoryKind::Replace)
                    };
                    cx.notify();
                })),
            )
            .child(panel_button(
                self.loc.get("find.replace_one").to_string(),
                "replace-one",
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.do_replace(cx);
                }),
            ))
            .child(panel_button(
                self.loc.get("find.replace_all").to_string(),
                "replace-all",
                cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.do_replace_all(window, cx);
                }),
            ));

        let options_row = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(div().w(px(64.0)).flex_shrink_0())
            .child(toggle_chip(
                self.loc.get("opt.match_case").to_string(),
                "opt-match-case",
                self.match_case,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.match_case = !this.match_case;
                    this.search_scope = None;
                    this.search_scope_ready = false;
                    this.sync_smart_highlight_options(cx);
                    cx.notify();
                }),
            ))
            .child(toggle_chip(
                self.loc.get("opt.whole_word").to_string(),
                "opt-whole-word",
                self.whole_word,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.whole_word = !this.whole_word;
                    this.search_scope = None;
                    this.search_scope_ready = false;
                    this.sync_smart_highlight_options(cx);
                    cx.notify();
                }),
            ))
            .child(toggle_chip(
                self.loc.get("opt.regex").to_string(),
                "opt-regex",
                self.regex,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.regex = !this.regex;
                    this.search_scope = None;
                    this.search_scope_ready = false;
                    cx.notify();
                }),
            ))
            .child(toggle_chip(
                self.loc.get("opt.wrap").to_string(),
                "opt-wrap",
                self.wrap_around,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.wrap_around = !this.wrap_around;
                    this.search_scope = None;
                    this.search_scope_ready = false;
                    cx.notify();
                }),
            ))
            .child(toggle_chip(
                self.loc.get("opt.in_selection").to_string(),
                "opt-in-selection",
                self.in_selection,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.in_selection = !this.in_selection;
                    this.search_scope = None;
                    this.search_scope_ready = false;
                    cx.notify();
                }),
            ))
            .child(toggle_chip(
                self.loc.get("opt.backward").to_string(),
                "opt-backward",
                self.backward,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.backward = !this.backward;
                    cx.notify();
                }),
            ))
            .child(toggle_chip(
                self.loc.get("opt.fold_kana").to_string(),
                "opt-fold-kana",
                self.fold_kana,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.fold_kana = !this.fold_kana;
                    this.search_scope = None;
                    this.search_scope_ready = false;
                    cx.notify();
                }),
            ));

        let mark_options_row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .child(div().w(px(64.0)).flex_shrink_0())
            .child(toggle_chip(
                self.loc.get("find.bookmark_line").to_string(),
                "opt-mark-bookmark-line",
                self.config.mark_bookmark_line,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.config.mark_bookmark_line = !this.config.mark_bookmark_line;
                    let _ = this.config.save();
                    cx.notify();
                }),
            ))
            .child(toggle_chip(
                self.loc.get("find.purge_before_search").to_string(),
                "opt-mark-purge",
                self.config.mark_purge_before_search,
                cx.listener(|this, _: &ClickEvent, _window, cx| {
                    this.config.mark_purge_before_search = !this.config.mark_purge_before_search;
                    let _ = this.config.save();
                    cx.notify();
                }),
            ));

        let history_row = self.history_menu.map(|kind| {
            let entries = match kind {
                HistoryKind::Find => self.config.find_history.clone(),
                HistoryKind::Replace => self.config.replace_history.clone(),
            };
            let items: Vec<gpui::AnyElement> = entries
                .iter()
                .take(8)
                .enumerate()
                .map(|(i, entry)| {
                    let label = entry.clone();
                    let entry = entry.clone();
                    div()
                        .id(("hist-item", i))
                        .px(px(8.0))
                        .py(px(2.0))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::hover_bg())))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                            let input = match kind {
                                HistoryKind::Find => this.find_input.clone(),
                                HistoryKind::Replace => this.replace_input.clone(),
                            };
                            input.update(cx, |input, cx| input.set_value(entry.clone(), cx));
                            this.history_menu = None;
                            cx.notify();
                        }))
                        .child(label)
                        .into_any_element()
                })
                .collect();
            div()
                .flex()
                .flex_col()
                .px(px(72.0))
                .text_color(rgb(theme::text_muted()))
                .children(items)
        });

        div()
            .key_context("FindPanel")
            .flex()
            .flex_col()
            .gap(px(6.0))
            .px(px(8.0))
            .py(px(6.0))
            .bg(rgb(theme::panel_bg()))
            .border_t_1()
            .border_color(rgb(theme::chrome_border()))
            .text_sm()
            .text_color(rgb(theme::text()))
            .child(find_row)
            .children(self.replace_mode.then_some(replace_row))
            .children(history_row)
            .child(options_row)
            .child(mark_options_row)
    }

    pub(super) fn render_goto_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        div()
            .key_context("GoToPanel")
            .id("goto-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.goto_open = false;
                cx.notify();
            }))
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .id("dialog-stop-8")
                    .on_click(cx.listener(|_, _: &ClickEvent, _window, cx| {
                        cx.stop_propagation();
                    }))
                    .w(px(340.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .p(px(16.0))
                    .rounded_md()
                    .bg(rgb(theme::surface()))
                    .border_1()
                    .border_color(rgb(theme::chrome_border()))
                    .text_sm()
                    .text_color(rgb(theme::text()))
                    .child(self.loc.get("goto.label").to_string())
                    .child(
                        div()
                            .h(px(text_input::INPUT_HEIGHT))
                            .border_1()
                            .border_color(rgb(theme::chrome_border()))
                            .rounded_md()
                            .overflow_hidden()
                            .child(self.goto_input.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(dialog_button(
                                self.loc.get("button.go").to_string(),
                                "goto-go",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.confirm_goto(window, cx);
                                }),
                            ))
                            .child(dialog_button(
                                self.loc.get("button.cancel").to_string(),
                                "goto-cancel",
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.goto_open = false;
                                    this.focus_active(window, cx);
                                    cx.notify();
                                }),
                            )),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file_match(line: usize) -> npp_core::FileMatch {
        npp_core::FileMatch {
            path: PathBuf::from("/tmp/a.txt"),
            line,
            text: format!("line {line}"),
        }
    }

    #[test]
    fn fif_results_purge_or_accumulate() {
        let mut existing = vec![file_match(0)];
        merge_fif_results(&mut existing, vec![file_match(1)], false);
        assert_eq!(
            existing.iter().map(|m| m.line).collect::<Vec<_>>(),
            vec![0, 1]
        );
        merge_fif_results(&mut existing, vec![file_match(2)], true);
        assert_eq!(existing.iter().map(|m| m.line).collect::<Vec<_>>(), vec![2]);
    }
}
