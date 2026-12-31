# tinytoys (app shell)

Tray, settings window, module registry, hotkeys, settings and notices. Data lives under
`TINYTOYS_DATA_DIR` when set; a second start with the same folder opens the settings window of
the first and exits with code 0.

## Window and sidebar layout

The settings window prefers `960 x 720` client and defaults to `720 x 480` minimum client. On
creation, restore, and monitor/DPI changes it clamps outer bounds to the monitor work area using
actual non-client insets, relaxing affected minimums if the work area is smaller and preserving a
restored size when it fits (`src/sidebar_layout.rs`, `src/window.rs`).

The sidebar renders all 16 destinations in one `ScrollArea` (no inner tool viewport), interpolating
row/band/gap heights across `476 / 528 / 620 / 700 px` (rules below `620 px`, headings from
`620 px`, spare height above `700 px` only before `App`, cumulative edges rounded once at device
scale) and width `192 + clamp(W - 800, 0, 168) / 3` (`52 px` icon rail only below `664 px` wide).
On overflow (`H < 476` or wrapped labels) all rows scroll together with a `12 px` right gutter and
`2 px` `Tokens.text2` edge cues; selected and keyboard-focused entries reveal from actual row
bounds with a `4 px` margin. Overview cards keep icon, name, switch, status and shortcut at every
height (`84..88 px` min, growing grid rows together) and scroll on short screens.

## Plugging in a tool

1. Write a crate under `crates/modules/` that implements `tt_core::Module`. Its `hotkeys()`
   uses the action ids of `src/catalog.rs` (`catalog::bindings` builds them; add new actions
   there). Never call the app back synchronously: `ModuleContext` queues every request.
2. Add it to `create` in `src/modules.rs`, in the order of `catalog::TOOLS`.
3. Add setting groups as children of the page in `ui/pages/<tool>.slint`, and fill them in
   `src/pages/<tool>.rs` (`wire` runs for every new settings window). Share state with the
   module through an `Rc` made in `modules.rs`. Write settings with
   `app.change(|c| c.edit(|settings| ...))`.
4. Wrap the module's own Slint callbacks and timers in `context.guard(..)`. Theme values for
   its windows: `context.appearance()`, again on `settings_changed` and
   `SystemEvent::SettingsChanged`. Change settings with `context.edit_settings(..)`.
5. Tray: the entry of a tool is in `src/app/tray/model.rs`; `tray_items()` offers only what
   belongs to a running state (stop a recording), and its picture goes into `tray/icons.rs`. Call
   `ModuleContext::refresh_status` when they, `status()`, `is_active()` or `tray_tooltip()`
   change.

## Recording shortcuts

While recording, every TinyToys hotkey is released and key presses are read from the focused
window; the capture-keys hook is removed meanwhile. Limits: a combination another program registered, or one
Windows reserves (Win+L, most Win+letter shell shortcuts), never reaches the window, so it
cannot be recorded and no message appears. Numpad keys, media keys and Print Screen are not
supported. On non-US layouts punctuation may map to another key. Tab and Shift+Tab move to
Clear, Reset and Cancel, where keys are not recorded; Esc cancels. Shift alone is only
accepted with F1 to F24, and Alt+F4 never. Modifiers come from the window's
events, not from the current key state.

To bring a window to the front use `tt_win::focus::Target::activate`, never winit's
`focus_window`: it injects an Alt press to get the foreground, and that Alt can stay down.

## Accessible ids

`<tool>` is `advanced-copy`, `always-on-top`, `color-picker`, `awake`, `desk-notes`,
`converter`, `compare-format`, `performance`, `screen-capture` or `http-client`.
`<action>` is an id from `src/catalog.rs`, for example `paste-popup`.

| Where | Ids |
|---|---|
| Sidebar | `nav-overview`, `nav-quick-access`, `nav-quick-switch`, `nav-<tool>`, `nav-shortcuts`, `nav-general`, `nav-about` |
| Overview | `open-tinytoys-shortcut`, `open-quick-access`, `switch-quick-access`, `status-quick-access`, `open-quick-switch`, `switch-quick-switch`, `status-quick-switch`, `open-<tool>`, `switch-<tool>`, `status-<tool>`, `fix-shortcut` |
| Quick Switch settings | `switcher-enabled`, `switcher-layout-list`, `switcher-layout-thumbnails`, `switcher-layout-compact`, `open-quick-switch-page`, `shortcut-open-window-switcher-keys` |
| Tool page | `switch-<tool>`, `shortcut-<action>` rows, `more-shortcuts` (Advanced Copy) |
| Advanced Copy settings | `switch-restore-clipboard`, `restore-delay`, `separator` (`separator-new-line`, `-blank-line`, `-space`, `-custom`), `custom-separator`, `collected-count`, `clear-collection`, `copy-timeout` |
| Always On Top settings | `pinned-list`, `unpin-<index>`, `unpin-all`, `switch-show-border`, `border-color` (`border-color-tool`, `-accent`, `-custom`), `custom-border-color`, `border-thickness`, `switch-pin-sound`, `excluded-app-name`, `add-excluded-app`, `remove-excluded-<index>` |
| Awake settings | `awake-mode-off`, `-indefinite`, `-duration`, `-until`, `duration-30`, `-60`, `-120`, `-custom`, `custom-duration`, `until-time`, `switch-keep-screen-on`, `awake-status`, `stop-now` |
| Color Picker settings | `pick-color`, `format-hex` (`-rgb`, `-hsl`, `-oklch`), `after-pick-copy`, `after-pick-details`, `recent-<index>`, `remove-recent-<index>`, `clear-recent`, `history-size` |
| Magnifier (title `TinyToys color picker`) | `loupe-code` (value: the code shown) |
| Color details window (title `Color details`) | `copy-hex`, `copy-rgb`, `copy-hsl`, `copy-oklch` |
| Desk Notes settings | `new-note-button`, `new-checklist-button`, `all-notes-button`, `note-color` (`note-color-straw`, `-clay`, `-sage`, `-mist`, `-lilac`, `-paper`), `note-text-size`, `trash-days`, `open-notes-folder` |
| Converter settings | `open-converter`, `work-start`, `work-end` |
| Converter window (title `Converter`) | `converter-window`, `tab-units`, `tab-time`, `tab-zones` |
| Converter, Units | `unit-query`, `unit-readas`, `unit-alt-<n>`, `unit-category`, `value-from`, `value-to`, `unit-from`, `unit-to`, `unit-swap`, `copy-number`, `copy-with-unit`, `common-<unit id>` |
| Converter, Time | `time-mode-<instant\|duration\|difference\|add>`, `time-input`, `time-now`, `time-readas`, `time-choice-<index>`, `time-out-<label>`, `duration-input`, `diff-from`, `diff-to`, `add-start`, `add-sign`, `add-amount` |
| Converter, Time zones | `place-add`, `place-filter`, `place-result-<n>`, `zone-date`, `zone-time`, `zone-in`, `zone-now`, `zone-choice-0`, `zone-choice-1`, `place-list`, `place-<n>`, `place-<n>-up`, `-down`, `-home`, `-remove`, `zone-moment`, `zone-overlap`, `zone-copy`, `zone-help`, `zone-help-popup` |
| Compare & Format settings | `open-compare-format`, `default-indent`, `default-diff-view` |
| Compare & Format window (title `Compare & Format`) | `cf-window`, `cf-tab-format`, `cf-tab-compare`, `cf-status`, `cf-go-to-error`, `cf-cancel`, `cf-go-to-line` |
| Compare & Format, Format | `cf-format`, `cf-mode-beautify`, `-minify`, `cf-indent`, `cf-view-text`, `-tree`, `cf-input`, `cf-input-viewer` (large input), `cf-paste`, `cf-open`, `cf-clear`, `cf-result`, `cf-copy-result`, `cf-save-as`, `cf-duplicates`, `cf-tree`, `cf-tree-search`, `cf-tree-count`, `cf-expand-all`, `cf-collapse-all`, `cf-copy-path`, `cf-copy-value` |
| Compare & Format, Compare | `cf-stage-inputs`, `-result`, `cf-compare`, `cf-swap`, `cf-as-json`, `cf-diff-side`, `-unified`, `cf-whitespace`, `cf-ignore-case`, `cf-ignore-eol`, `cf-collapse`, `cf-prev-change`, `cf-next-change`, `cf-left`, `cf-right`, `cf-left-paste`, `-open`, `-clear`, `cf-right-paste`, `-open`, `-clear`, `cf-diff` |
| Performance settings | `open-performance`, `set-perf-interval` (`set-perf-interval-1`, `-2`, `-5`), `set-perf-group` |
| Performance settings, Overlay | `set-perf-overlay-show`, `-layout` (`-layout-compact`, `-expanded`), `-corner`, `-monitor`, `-opacity`, `-size` (`-size-small`, `-medium`, `-large`), `-when` (`-when-always`, `-fullscreen`), `-metric-<id>`, `-preview` |
| Performance settings, FPS | `set-perf-fps-state`, `-turn-on`, `-retry`, `-remove`; dialog `set-perf-fps-dialog-title`, `-body`, `-cancel`, `-continue`, `-remove` |
| Overlay window (title `TinyToys overlay`) | `overlay`, `overlay-metric-<id>` |
| Performance window (title `Performance`) | `perf-window`, `perf-tab-processes`, `-performance`, `-system` |
| Performance, Processes | `proc-search`, `proc-filter` (`proc-filter-all`, `-apps`, `-background`), `proc-group`, `proc-end`, `proc-details-button`, `proc-list`, `proc-col-name`, `-pid`, `-cpu`, `-memory`, `-io`, `-gpu`, `proc-row-<pid>`, `proc-group-<key hash>`, `proc-empty`, `proc-stale`, `proc-status` |
| Performance, details, menu and dialog | `proc-details`, `proc-details-close`, `-end`, `-tree`, `-open`, `-more`, `proc-copy-path`, `proc-copy-command`, `proc-menu`, `menu-<item>`, `dlg-title`, `dlg-body`, `dlg-cancel`, `dlg-confirm`, `dlg-taskmgr` |
| Performance, Performance tab | `perf-interval`, `perf-pause`, `perf-devices`, `perf-device-<id>`, `perf-title`, `perf-subtitle`, `perf-message`, `perf-total`, `perf-per-core`, `perf-graph-<id>`, `perf-value-<name>` |
| Performance, System info tab | `sys-refresh`, `sys-copy-all`, `sys-sections`, `sys-nav-overview`, `sys-nav-<section>`, `sys-page`, `sys-heading`, `sys-tile-<page number>`, `sys-section-<section>`, `sys-copy-overview`, `sys-copy-<section>`, `sys-row-<section>`, `sys-missing-<section>`, `sys-loading-<section>`, `sys-failed-<section>`, `sys-retry-<section>`, `sys-vendor-note`, `sys-turn-on`, `sys-devmgr` |
| Screen Capture settings | `capture-now`, `set-capture-use-windows-keys`, `set-capture-show-card`, `-auto-save`, `-screenshots-folder`, `-recordings-folder`, `-frame-rate` (`-frame-rate-30`, `-60`) |
| Capture overlay chrome (title `TinyToys screen capture`) | `cap-mode-region`, `-window`, `-screen`, `-scrolling`, `cap-delay`, `cap-delay-3`, `-5`, `-10`, `cap-last-region`, `cap-close`, `cap-copy`, `cap-save`, `cap-annotate`, `cap-scrolling`, `cap-edit`, `cap-cancel`, `cap-message`, `cap-countdown` |
| Capture annotate bar and text box | `cap-tool-<select\|arrow\|box\|line\|pen\|text\|highlight\|number\|hide\|crop>`, `cap-undo`, `cap-redo`, `cap-colour-<0-5>`, `cap-width-<0-2>`, `cap-hide-solid`, `cap-hide-pixelate`, `cap-cell-smaller`, `cap-cell-larger`, `cap-done`, `cap-keep`, `cap-discard`, `cap-text` |
| Scrolling panel | `cap-scroll-height`, `-message`, `-limit`, `-auto`, `-stop`, `-cancel`, `-done`, `-preview`, `-again`, `-dismiss`, `cap-copy`, `cap-save`, `cap-keep`, `cap-discard` |
| Capture card (title `Last capture`) | `cap-card`, `cap-message`, `cap-dismiss`, `cap-copy`, `cap-save`, `cap-preview-open`, `cap-error`, `cap-note` |
| Capture preview | `cap-preview`, `cap-size`, `cap-marks`, `cap-copy`, `cap-save`, `cap-annotate`, `cap-crop`, `cap-apply-crop`, `cap-cancel-crop`, `cap-zoom-in`, `cap-zoom-out`, `cap-fit-width`, `cap-actual-size`, `cap-message`, `cap-keep`, `cap-discard` |
| HTTP Client settings | `open-http-client`, `set-http-collections-folder`, `-timeout`, `-follow-redirects`, `-proxy` (`-proxy-system`, `-none`, `-manual`), `-proxy-address`, `-history`, `-history-entries`, `-history-bodies`, `-forget-secrets`, `-forget-allowed`, `-forget-certificates` |
| Shortcut editor | `shortcut-<action>-keys` (value `Set`, `Not set` or `Recording`), `-clear`, `-reset`, `-cancel`, `-message` |
| Shortcuts | `shortcut-search`, `needs-attention`, `shortcut-<action>-status` |
| General | `switch-start-with-windows`, `theme-system`, `theme-light`, `theme-dark`, `switch-play-sounds`, `open-settings-folder`, `reset-settings`, `reset-confirm`, `reset-cancel` |
| About | `version`, `source-link` |
| Notice window (title `TinyToys notice`) | `notice-action` |
