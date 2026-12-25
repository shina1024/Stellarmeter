use crate::config::GlobalSettings;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
    sync::{OnceLock, RwLock},
};
use windows::{
    Win32::Globalization::{
        GetLocaleInfoEx, GetUserDefaultUILanguage, LCIDToLocaleName, LOCALE_SENGLISHDISPLAYNAME,
        LOCALE_SENGLISHLANGUAGENAME, LOCALE_SNATIVELANGUAGENAME, LOCALE_SPARENT,
    },
    core::PCWSTR,
};

pub mod id {
    pub const MANAGE: u32 = 2002;
    pub const ABOUT: u32 = 2003;
    pub const HELP: u32 = 2004;
    pub const SKINS: u32 = 2005;
    pub const NO_SKINS: u32 = 2006;
    pub const DISABLE_DRAGGING: u32 = 2008;
    pub const LAYOUTS: u32 = 2009;
    pub const REFRESH_ALL: u32 = 2012;
    pub const DEBUG_MODE: u32 = 2018;
    pub const EXIT: u32 = 2019;
    pub const VARIANTS: u32 = 2020;
    pub const SETTINGS: u32 = 2021;
    pub const AUTO_SELECT_MONITOR: u32 = 2026;
    pub const DRAGGABLE: u32 = 2051;
    pub const SNAP_TO_EDGES: u32 = 2053;
    pub const KEEP_ON_SCREEN: u32 = 2055;
    pub const EDIT_SKIN: u32 = 2057;
    pub const REFRESH_SKIN: u32 = 2058;
    pub const UNLOAD_SKIN: u32 = 2059;
    pub const CLOSE: u32 = 2060;
    pub const LOG: u32 = 2062;
    pub const PLUGINS: u32 = 2065;
    pub const VERSION: u32 = 2066;
    pub const ERROR: u32 = 2074;
    pub const WARNING: u32 = 2075;
    pub const NOTICE: u32 = 2076;
    pub const DEBUG: u32 = 2077;
    pub const MANAGE_RAINMETER: u32 = 2081;
    pub const ACTIVE_SKINS: u32 = 2082;
    pub const LOAD: u32 = 2086;
    pub const REFRESH: u32 = 2088;
    pub const EDIT: u32 = 2089;
    pub const SAVE_NEW_LAYOUT: u32 = 2102;
    pub const LAYOUT_DESCRIPTION: u32 = 2103;
    pub const SAVE_AS_EMPTY_LAYOUT: u32 = 2104;
    pub const EXCLUDE_UNUSED_SKINS: u32 = 2105;
    pub const INCLUDE_WALLPAPER: u32 = 2106;
    pub const SAVE: u32 = 2108;
    pub const SAVED_LAYOUTS: u32 = 2109;
    pub const DELETE: u32 = 2110;
    pub const LANGUAGE_COLON: u32 = 2114;
    pub const GENERAL: u32 = 2115;
    pub const RESET_STATISTICS: u32 = 2117;
    pub const LAYOUT_ALREADY_EXISTS: u32 = 2122;
    pub const LAYOUT_DELETE: u32 = 2124;
    pub const EDITOR_COLON: u32 = 2137;
    pub const SHOW_NOTIFICATION_AREA_ICON: u32 = 2139;
    pub const CUSTOM_SKIN_ACTIONS: u32 = 2146;
    pub const HARDWARE_ACCELERATED: u32 = 2153;
    pub const RESTART_CONFIRM: u32 = 2154;
    pub const DOWNLOAD_UPDATE_AUTO: u32 = 2160;
    pub const ZOOM: u32 = 2164;
    pub const DEFAULT: u32 = 2171;
    pub const SKIN_SELECTED: u32 = 2172;
    pub const SKINS_SELECTED: u32 = 2173;
    pub const SELECT_ALL_SKINS: u32 = 2174;
    pub const REFRESH_SELECTION: u32 = 2175;
    pub const UNLOAD_SELECTION: u32 = 2176;
    pub const DISPLAY: u32 = 2180;
    pub const NETWORK: u32 = 2181;
    pub const CANCEL: u32 = 2190;
    pub const WORK_AREA: u32 = 2217;
    pub const DEFAULT_ZOOM_COLON: u32 = 2232;
    pub const THEME_COLON: u32 = 2246;
    pub const AUTO: u32 = 2247;
    pub const LIGHT: u32 = 2248;
    pub const DARK: u32 = 2249;
    pub const GAME_MODE: u32 = 2800;
    pub const GAME_MODE_FULL_SCREEN: u32 = 2803;
    pub const GAME_MODE_PROCESS_LIST_COLON: u32 = 2805;
    pub const GAME_MODE_ACTIONS_ON_START: u32 = 2807;
    pub const GAME_MODE_ACTIONS_ON_STOP: u32 = 2808;
    pub const GAME_MODE_ACTIONS_DESCRIPTION: u32 = 2809;
    pub const GAME_MODE_ACTIONS_UNLOAD_ALL: u32 = 2810;
    pub const GAME_MODE_ACTIONS_CURRENT: u32 = 2811;
    pub const ADD_FOLDER: u32 = 3003;
    pub const REPLACE: u32 = 3110;

    const CUSTOM: u32 = 0x8000;
    pub const NO_SAVED_LAYOUTS: u32 = CUSTOM + 1;
    pub const LAYOUT_NAME_LABEL: u32 = CUSTOM + 2;
    pub const LAYOUT_NAME_PLACEHOLDER: u32 = CUSTOM + 3;
    pub const OVERWRITE: u32 = CUSTOM + 4;
    pub const PERCENT_HINT: u32 = CUSTOM + 5;
    pub const FORCE_ALL_ZOOM: u32 = CUSTOM + 6;
    pub const USE_ASSOCIATION: u32 = CUSTOM + 7;
    pub const BROWSE: u32 = CUSTOM + 8;
    pub const CLICK_TO_SWITCH: u32 = CUSTOM + 9;
    pub const LOADING: u32 = CUSTOM + 10;
    pub const SEARCH_FAILED: u32 = CUSTOM + 11;
    pub const NO_ACTIVE_SKINS: u32 = CUSTOM + 12;
    pub const NO_SKINS_FOUND: u32 = CUSTOM + 13;
    pub const ALL: u32 = CUSTOM + 14;
    pub const SEARCHING: u32 = CUSTOM + 15;
    pub const RESCAN: u32 = CUSTOM + 16;
    pub const CANNOT_LOAD_SKIN: u32 = CUSTOM + 17;
    pub const SEARCHING_SKINS: u32 = CUSTOM + 18;
    pub const CHECK_FOLDER_RESCAN: u32 = CUSTOM + 19;
    pub const SELECT_FROM_ALL: u32 = CUSTOM + 20;
    pub const ADD_INI_RESCAN: u32 = CUSTOM + 21;
    pub const ON_DESKTOP: u32 = CUSTOM + 22;
    pub const NOT_SHOWN: u32 = CUSTOM + 23;
    pub const UPDATE_EVERY: u32 = CUSTOM + 24;
    pub const NO_AUTO_UPDATE: u32 = CUSTOM + 25;
    pub const CLOSE_DISPLAY: u32 = CUSTOM + 26;
    pub const SHOW_ON_DESKTOP: u32 = CUSTOM + 27;
    pub const LAYOUT_NAME_REQUIRED: u32 = CUSTOM + 28;
    pub const CHOOSE_EDITOR: u32 = CUSTOM + 29;
    pub const SAVED: u32 = CUSTOM + 30;
    pub const INI_MISSING: u32 = CUSTOM + 31;
    pub const GAME_PROCESS_HINT: u32 = CUSTOM + 32;
    pub const GAME_EXCLUDE_HINT: u32 = CUSTOM + 33;
    pub const NO_LOG_MESSAGES: u32 = CUSTOM + 34;
    pub const DISABLED: u32 = CUSTOM + 35;
    pub const FILE: u32 = CUSTOM + 36;
    pub const PATH: u32 = CUSTOM + 37;
    pub const SIZE: u32 = CUSTOM + 38;
    pub const UPDATE: u32 = CUSTOM + 39;
    pub const NO_DISPLAYS: u32 = CUSTOM + 40;
    pub const UNKNOWN: u32 = CUSTOM + 41;
    pub const DISPLAY_FORMAT: u32 = CUSTOM + 42;
    pub const BOUNDS: u32 = CUSTOM + 43;
    pub const REFRESH_RATE: u32 = CUSTOM + 44;
    pub const NETWORK_STATISTICS: u32 = CUSTOM + 45;
    pub const STATISTICS_FILE: u32 = CUSTOM + 46;
    pub const NETWORK_STATS_HINT: u32 = CUSTOM + 47;
    pub const BUILT_IN: u32 = CUSTOM + 48;
    pub const ABOUT_STELLARMETER: u32 = CUSTOM + 49;
    pub const TAGLINE: u32 = CUSTOM + 50;
    pub const VERSION_FORMAT: u32 = CUSTOM + 51;
    pub const DEBUG_STELLARMETER: u32 = CUSTOM + 52;
    pub const SAMPLES: u32 = CUSTOM + 53;
    pub const GAME_PROCESS_MODE: u32 = CUSTOM + 54;
}

const ENGLISH: &[(u32, &str)] = &[
    (id::MANAGE, "Manage"),
    (id::ABOUT, "About"),
    (id::HELP, "Help"),
    (id::SKINS, "Skins"),
    (id::NO_SKINS, "No skins available"),
    (id::DISABLE_DRAGGING, "Disable dragging"),
    (id::LAYOUTS, "Layouts"),
    (id::REFRESH_ALL, "Refresh all"),
    (id::DEBUG_MODE, "Debug mode"),
    (id::EXIT, "Exit"),
    (id::VARIANTS, "Variants"),
    (id::SETTINGS, "Settings"),
    (
        id::AUTO_SELECT_MONITOR,
        "Auto-select based on window position",
    ),
    (id::DRAGGABLE, "Draggable"),
    (id::SNAP_TO_EDGES, "Snap to edges"),
    (id::KEEP_ON_SCREEN, "Keep on screen"),
    (id::EDIT_SKIN, "Edit skin"),
    (id::REFRESH_SKIN, "Refresh skin"),
    (id::UNLOAD_SKIN, "Unload skin"),
    (id::CLOSE, "Close"),
    (id::LOG, "Log"),
    (id::PLUGINS, "Plugins"),
    (id::VERSION, "Version"),
    (id::ERROR, "Error"),
    (id::WARNING, "Warning"),
    (id::NOTICE, "Notice"),
    (id::DEBUG, "Debug"),
    (id::MANAGE_RAINMETER, "Manage Rainmeter"),
    (id::ACTIVE_SKINS, "Active skins"),
    (id::LOAD, "Load"),
    (id::REFRESH, "Refresh"),
    (id::EDIT, "Edit"),
    (id::SAVE_NEW_LAYOUT, "Save new layout"),
    (
        id::LAYOUT_DESCRIPTION,
        "A layout allows you to save and restore the current state of your Rainmeter setup, including the positions of loaded and unloaded skins. The skin folders and files are not saved.",
    ),
    (id::SAVE_AS_EMPTY_LAYOUT, "Save as empty layout"),
    (id::EXCLUDE_UNUSED_SKINS, "Exclude unloaded skins"),
    (id::INCLUDE_WALLPAPER, "Include current wallpaper"),
    (id::SAVE, "Save"),
    (id::SAVED_LAYOUTS, "Saved layouts"),
    (id::DELETE, "Delete"),
    (id::LANGUAGE_COLON, "Language:"),
    (id::GENERAL, "General"),
    (id::RESET_STATISTICS, "Reset statistics"),
    (
        id::LAYOUT_ALREADY_EXISTS,
        "The layout \"%1\" already exists.\n\nDo you want to replace it?",
    ),
    (
        id::LAYOUT_DELETE,
        "Are you sure you want to delete the layout \"%1\"?",
    ),
    (id::EDITOR_COLON, "Editor:"),
    (
        id::SHOW_NOTIFICATION_AREA_ICON,
        "Show notification area icon",
    ),
    (id::CUSTOM_SKIN_ACTIONS, "Custom skin actions"),
    (id::HARDWARE_ACCELERATED, "Use hardware acceleration"),
    (
        id::RESTART_CONFIRM,
        "This change requires Rainmeter to be restarted.\n\nWould you like to restart Rainmeter now?",
    ),
    (id::DOWNLOAD_UPDATE_AUTO, "Download updates automatically"),
    (id::ZOOM, "Zoom"),
    (id::DEFAULT, "Default"),
    (id::SKIN_SELECTED, "%1 skin selected"),
    (id::SKINS_SELECTED, "%1 skins selected"),
    (id::SELECT_ALL_SKINS, "Select all skins"),
    (id::REFRESH_SELECTION, "Refresh selection"),
    (id::UNLOAD_SELECTION, "Unload selection"),
    (id::DISPLAY, "Display"),
    (id::NETWORK, "Network"),
    (id::CANCEL, "Cancel"),
    (id::WORK_AREA, "Work area"),
    (id::DEFAULT_ZOOM_COLON, "Default zoom:"),
    (id::THEME_COLON, "Theme:"),
    (id::AUTO, "Auto"),
    (id::LIGHT, "Light"),
    (id::DARK, "Dark"),
    (id::GAME_MODE, "Game mode"),
    (id::GAME_MODE_FULL_SCREEN, "Full-screen games"),
    (id::GAME_MODE_PROCESS_LIST_COLON, "Additional process list:"),
    (id::GAME_MODE_ACTIONS_ON_START, "On start"),
    (id::GAME_MODE_ACTIONS_ON_STOP, "On stop"),
    (
        id::GAME_MODE_ACTIONS_DESCRIPTION,
        "Select the action to perform when starting/stopping game mode. \"On start\" can unload all skins or load a layout. \"On stop\" can reload the current layout or another layout.",
    ),
    (id::GAME_MODE_ACTIONS_UNLOAD_ALL, "Unload all skins"),
    (id::GAME_MODE_ACTIONS_CURRENT, "Load current layout"),
    (id::ADD_FOLDER, "Add folder"),
    (id::REPLACE, "Replace"),
    (id::NO_SAVED_LAYOUTS, "No saved layouts"),
    (id::LAYOUT_NAME_LABEL, "Layout name"),
    (id::LAYOUT_NAME_PLACEHOLDER, "Example: Night layout"),
    (id::OVERWRITE, "Overwrite"),
    (id::PERCENT_HINT, "% (10-500)"),
    (id::FORCE_ALL_ZOOM, "Force all skins to default zoom"),
    (id::USE_ASSOCIATION, "Use file association"),
    (id::BROWSE, "Browse…"),
    (id::CLICK_TO_SWITCH, "Click to switch"),
    (id::LOADING, "Loading…"),
    (id::SEARCH_FAILED, "Search failed"),
    (id::NO_ACTIVE_SKINS, "No active skins"),
    (id::NO_SKINS_FOUND, "No skins found"),
    (id::ALL, "All"),
    (id::SEARCHING, "Searching"),
    (id::RESCAN, "Rescan"),
    (id::CANNOT_LOAD_SKIN, "Unable to load skin"),
    (id::SEARCHING_SKINS, "Searching for skins"),
    (id::CHECK_FOLDER_RESCAN, "Check the folder and rescan."),
    (id::SELECT_FROM_ALL, "Select a skin from All."),
    (id::ADD_INI_RESCAN, "Add an INI file and rescan.\n{0}"),
    (id::ON_DESKTOP, "Shown on desktop"),
    (id::NOT_SHOWN, "Not shown"),
    (id::UPDATE_EVERY, "{0} s update"),
    (id::NO_AUTO_UPDATE, "No automatic update"),
    (id::CLOSE_DISPLAY, "Close display"),
    (id::SHOW_ON_DESKTOP, "Show on desktop"),
    (
        id::LAYOUT_NAME_REQUIRED,
        "Enter a layout name (@Backup cannot be used).",
    ),
    (id::CHOOSE_EDITOR, "Choose skin editor"),
    (id::SAVED, "Saved"),
    (id::INI_MISSING, "No INI files found. {0}"),
    (
        id::GAME_PROCESS_HINT,
        "Process names (one per line, including .exe)",
    ),
    (
        id::GAME_EXCLUDE_HINT,
        "Rainmeter.exe is automatically excluded.",
    ),
    (id::NO_LOG_MESSAGES, "No log messages have been recorded."),
    (id::DISABLED, "Disabled"),
    (id::FILE, "File"),
    (id::PATH, "Path"),
    (id::SIZE, "Size"),
    (id::UPDATE, "Update"),
    (id::NO_DISPLAYS, "No displays found."),
    (id::UNKNOWN, "Unknown"),
    (id::DISPLAY_FORMAT, "Display {0}"),
    (id::BOUNDS, "Bounds"),
    (id::REFRESH_RATE, "Refresh"),
    (id::NETWORK_STATISTICS, "Network statistics"),
    (id::STATISTICS_FILE, "Statistics file"),
    (
        id::NETWORK_STATS_HINT,
        "Cumulative NetIn, NetOut, and NetTotal values are stored in this file.",
    ),
    (id::BUILT_IN, "Built-in"),
    (id::ABOUT_STELLARMETER, "About Stellarmeter"),
    (id::TAGLINE, "Rainmeter-compatible skin renderer"),
    (id::VERSION_FORMAT, "Version {0}"),
    (id::DEBUG_STELLARMETER, "Debug Stellarmeter"),
    (id::SAMPLES, "Samples"),
    (
        id::GAME_PROCESS_MODE,
        "Enable while process list is running",
    ),
];

const JAPANESE: &[(u32, &str)] = &[
    (id::MANAGE, "管理"),
    (id::ABOUT, "Rainmeter について"),
    (id::HELP, "ヘルプ"),
    (id::SKINS, "スキン"),
    (id::NO_SKINS, "利用できるスキンがありません"),
    (id::DISABLE_DRAGGING, "ドラッグを無効化"),
    (id::LAYOUTS, "レイアウト"),
    (id::REFRESH_ALL, "すべて再読み込み"),
    (id::DEBUG_MODE, "デバッグモード"),
    (id::EXIT, "終了"),
    (id::VARIANTS, "スキンの切り替え"),
    (id::SETTINGS, "設定"),
    (id::AUTO_SELECT_MONITOR, "スキンの位置に応じて自動的に選択"),
    (id::DRAGGABLE, "ドラッグを許可する"),
    (id::SNAP_TO_EDGES, "端に合わせる"),
    (id::KEEP_ON_SCREEN, "すべてを画面内に表示"),
    (id::EDIT_SKIN, "スキンを編集"),
    (id::REFRESH_SKIN, "スキンを再読み込み"),
    (id::UNLOAD_SKIN, "スキンを閉じる"),
    (id::CLOSE, "閉じる"),
    (id::LOG, "ログ"),
    (id::PLUGINS, "プラグイン"),
    (id::VERSION, "バージョン"),
    (id::ERROR, "エラー"),
    (id::WARNING, "警告"),
    (id::NOTICE, "通知"),
    (id::DEBUG, "デバッグ"),
    (id::MANAGE_RAINMETER, "Rainmeter の管理"),
    (id::ACTIVE_SKINS, "動作中のスキン"),
    (id::LOAD, "読み込む"),
    (id::REFRESH, "再読み込み"),
    (id::EDIT, "編集"),
    (id::SAVE_NEW_LAYOUT, "新しいレイアウトを保存"),
    (
        id::LAYOUT_DESCRIPTION,
        "レイアウトは現在の Rainmeter の状態を保存し、あとで復元できる機能です。読み込まれているスキンと読み込まれていないスキンの位置情報が含まれます。なお、スキンのフォルダーやファイルそのものは保存されません。",
    ),
    (id::SAVE_AS_EMPTY_LAYOUT, "空のレイアウトとして保存"),
    (id::EXCLUDE_UNUSED_SKINS, "使用していないスキンを除く"),
    (id::INCLUDE_WALLPAPER, "現在の壁紙を保存"),
    (id::SAVE, "保存"),
    (id::SAVED_LAYOUTS, "保存されたレイアウト"),
    (id::DELETE, "削除"),
    (id::LANGUAGE_COLON, "言語:"),
    (id::GENERAL, "共通の設定"),
    (id::RESET_STATISTICS, "統計をリセットする"),
    (
        id::LAYOUT_ALREADY_EXISTS,
        "レイアウト「%1」は既に存在しています。\n\n上書きしますか?",
    ),
    (id::LAYOUT_DELETE, "レイアウト「%1」を削除しますか?"),
    (id::EDITOR_COLON, "エディター:"),
    (
        id::SHOW_NOTIFICATION_AREA_ICON,
        "通知領域にアイコンを表示する",
    ),
    (id::CUSTOM_SKIN_ACTIONS, "カスタムスキンアクション"),
    (
        id::HARDWARE_ACCELERATED,
        "ハードウェア アクセラレーションを使用する",
    ),
    (
        id::RESTART_CONFIRM,
        "変更を適用するには Rainmeter の再起動が必要です。\n\n今すぐ再起動しますか?",
    ),
    (
        id::DOWNLOAD_UPDATE_AUTO,
        "アップデートを自動的にダウンロードする",
    ),
    (id::ZOOM, "ズーム"),
    (id::DEFAULT, "既定"),
    (id::SKIN_SELECTED, "%1 個のスキンを選択しています"),
    (id::SKINS_SELECTED, "%1 個のスキンを選択しています"),
    (id::SELECT_ALL_SKINS, "すべてのスキンを選択"),
    (id::REFRESH_SELECTION, "選択したスキンを再読み込み"),
    (id::UNLOAD_SELECTION, "選択したスキンを閉じる"),
    (id::DISPLAY, "ディスプレイ"),
    (id::NETWORK, "ネットワーク"),
    (id::CANCEL, "キャンセル"),
    (id::WORK_AREA, "作業領域"),
    (id::DEFAULT_ZOOM_COLON, "既定のズーム:"),
    (id::THEME_COLON, "テーマ:"),
    (id::AUTO, "自動"),
    (id::LIGHT, "ライト"),
    (id::DARK, "ダーク"),
    (id::GAME_MODE, "ゲームモード"),
    (id::GAME_MODE_FULL_SCREEN, "フルスクリーンゲーム"),
    (id::GAME_MODE_PROCESS_LIST_COLON, "追加プロセスリスト:"),
    (id::GAME_MODE_ACTIONS_ON_START, "開始時の動作"),
    (id::GAME_MODE_ACTIONS_ON_STOP, "停止時の動作"),
    (
        id::GAME_MODE_ACTIONS_DESCRIPTION,
        "ゲームモードを開始／停止したときに実行する動作を選びます。[開始時の動作] では、すべてのスキンを閉じるか、レイアウトを読み込むことができます。[停止時の動作] では、現在のレイアウトを再読み込みするか、別のレイアウトを読み込むことができます。",
    ),
    (id::GAME_MODE_ACTIONS_UNLOAD_ALL, "すべてのスキンを閉じる"),
    (id::GAME_MODE_ACTIONS_CURRENT, "現在のレイアウトを復元する"),
    (id::ADD_FOLDER, "フォルダーを追加"),
    (id::REPLACE, "置き換え"),
    (id::NO_SAVED_LAYOUTS, "保存済みレイアウトはありません"),
    (id::LAYOUT_NAME_LABEL, "レイアウト名"),
    (id::LAYOUT_NAME_PLACEHOLDER, "例: 夜間レイアウト"),
    (id::OVERWRITE, "上書き"),
    (id::PERCENT_HINT, "%（10〜500）"),
    (id::FORCE_ALL_ZOOM, "全スキンを既定の倍率に固定"),
    (id::USE_ASSOCIATION, "関連付けを使用"),
    (id::BROWSE, "参照…"),
    (id::CLICK_TO_SWITCH, "クリックで切替"),
    (id::LOADING, "読み込み中…"),
    (id::SEARCH_FAILED, "検索できませんでした"),
    (id::NO_ACTIVE_SKINS, "表示中のスキンはありません"),
    (id::NO_SKINS_FOUND, "スキンが見つかりません"),
    (id::ALL, "すべて"),
    (id::SEARCHING, "検索中"),
    (id::RESCAN, "再検索"),
    (id::CANNOT_LOAD_SKIN, "スキンを読み込めません"),
    (id::SEARCHING_SKINS, "スキンを検索しています"),
    (
        id::CHECK_FOLDER_RESCAN,
        "フォルダーを確認して再検索してください。",
    ),
    (
        id::SELECT_FROM_ALL,
        "「すべて」から表示するスキンを選んでください。",
    ),
    (
        id::ADD_INI_RESCAN,
        "INI ファイルを追加して再検索してください。\n{0}",
    ),
    (id::ON_DESKTOP, "デスクトップに表示中"),
    (id::NOT_SHOWN, "未表示"),
    (id::UPDATE_EVERY, "{0} 秒ごとに更新"),
    (id::NO_AUTO_UPDATE, "自動更新なし"),
    (id::CLOSE_DISPLAY, "表示を閉じる"),
    (id::SHOW_ON_DESKTOP, "デスクトップに表示"),
    (
        id::LAYOUT_NAME_REQUIRED,
        "レイアウト名を入力してください（@Backup は使用できません）",
    ),
    (id::CHOOSE_EDITOR, "スキンエディターを選択"),
    (id::SAVED, "保存しました"),
    (id::INI_MISSING, "INI がありません。{0}"),
    (
        id::GAME_PROCESS_HINT,
        "プロセス名（1 行に 1 つ、.exe を含む）",
    ),
    (
        id::GAME_EXCLUDE_HINT,
        "Rainmeter.exe は自動的に除外されます。",
    ),
    (id::NO_LOG_MESSAGES, "ログはまだありません。"),
    (id::DISABLED, "無効"),
    (id::FILE, "ファイル"),
    (id::PATH, "パス"),
    (id::SIZE, "サイズ"),
    (id::UPDATE, "更新"),
    (id::NO_DISPLAYS, "ディスプレイが見つかりません。"),
    (id::UNKNOWN, "不明"),
    (id::DISPLAY_FORMAT, "ディスプレイ {0}"),
    (id::BOUNDS, "表示範囲"),
    (id::REFRESH_RATE, "リフレッシュ"),
    (id::NETWORK_STATISTICS, "ネットワーク統計"),
    (id::STATISTICS_FILE, "統計ファイル"),
    (
        id::NETWORK_STATS_HINT,
        "NetIn、NetOut、NetTotal の累積値はこのファイルに保存されます。",
    ),
    (id::BUILT_IN, "組み込み"),
    (id::ABOUT_STELLARMETER, "Stellarmeter について"),
    (id::TAGLINE, "Rainmeter 互換スキンレンダラー"),
    (id::VERSION_FORMAT, "バージョン {0}"),
    (id::DEBUG_STELLARMETER, "Stellarmeter のデバッグ"),
    (id::SAMPLES, "サンプル"),
    (id::GAME_PROCESS_MODE, "プロセスリストの実行中に有効"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageInfo {
    pub lcid: u32,
    pub name: String,
}

#[derive(Clone, Debug)]
struct Catalog {
    lcid: u32,
    name: String,
    rtl: bool,
    strings: HashMap<u32, String>,
}

impl Catalog {
    fn load(dirs: &[PathBuf], requested: u32) -> Self {
        let mut loaded = if requested != 0 {
            load_from_dirs(dirs, requested)
        } else {
            None
        };
        let mut rtl = false;
        let lcid = if loaded.is_some() {
            rtl = loaded.as_ref().is_some_and(|language| language.rtl);
            requested
        } else if requested == 1041 {
            1041
        } else {
            loaded = load_from_dirs(dirs, 1033);
            rtl = loaded.as_ref().is_some_and(|language| language.rtl);
            1033
        };
        let mut strings = table(ENGLISH);
        if lcid == 1041 {
            strings.extend(table(JAPANESE));
        }
        if let Some(file) = &loaded {
            strings.extend(file.strings.clone());
        }
        let lcids = available_lcids(dirs);
        Self {
            lcid,
            name: language_label(lcid, has_primary_variants(&lcids, lcid)),
            rtl,
            strings,
        }
    }
}

fn table(entries: &[(u32, &str)]) -> HashMap<u32, String> {
    entries
        .iter()
        .map(|(id, value)| (*id, (*value).to_owned()))
        .collect()
}

struct RmLanguage {
    lcid: u32,
    rtl: bool,
    strings: HashMap<u32, String>,
}

fn load_from_dirs(dirs: &[PathBuf], lcid: u32) -> Option<RmLanguage> {
    for dir in dirs {
        let path = dir.join(format!("{lcid}.rmlang"));
        if let Ok(bytes) = fs::read(&path)
            && let Ok(mut language) = parse_rmlang(&bytes)
        {
            language.lcid = lcid;
            return Some(language);
        }
    }
    None
}

fn parse_rmlang(bytes: &[u8]) -> Result<RmLanguage, &'static str> {
    if bytes.len() < 12 || &bytes[..6] != b"RMLANG" || bytes[6] != 1 || bytes[7] > 1 {
        return Err("invalid RMLANG header");
    }
    let mut strings = HashMap::new();
    let mut offset = 12;
    while offset < bytes.len() {
        if bytes.len() - offset < 8 {
            return Err("truncated RMLANG entry");
        }
        let id = u32::from_le_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ]);
        let length = u32::from_le_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]) as usize;
        offset += 8;
        let byte_length = length
            .checked_add(1)
            .and_then(|length| length.checked_mul(2))
            .ok_or("RMLANG string length overflow")?;
        if byte_length > bytes.len() - offset || offset % 2 != 0 {
            return Err("invalid RMLANG string length");
        }
        let units = bytes[offset..offset + byte_length]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect::<Vec<_>>();
        if units.last().copied() != Some(0) {
            return Err("unterminated RMLANG string");
        }
        let value = String::from_utf16(&units[..length]).map_err(|_| "invalid RMLANG UTF-16")?;
        if strings.insert(id, value).is_some() {
            return Err("duplicate RMLANG string id");
        }
        offset += byte_length;
    }
    Ok(RmLanguage {
        lcid: 0,
        rtl: bytes[7] == 1,
        strings,
    })
}

fn language_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        dirs.push(dir.join("Languages"));
    }
    if let Some(dir) = crate::config::settings() {
        dirs.push(dir.join("Languages"));
    }
    if let Some(program_files) = std::env::var_os("ProgramFiles") {
        dirs.push(
            PathBuf::from(program_files)
                .join("Rainmeter")
                .join("Languages"),
        );
    }
    dirs
}

fn locale_string(locale: PCWSTR, kind: u32) -> Option<String> {
    let mut buffer = [0u16; 256];
    // SAFETY: locale is NUL-terminated and buffer is writable for the synchronous call.
    let size = unsafe { GetLocaleInfoEx(locale, kind, Some(&mut buffer)) };
    (size > 0).then(|| String::from_utf16_lossy(&buffer[..(size - 1) as usize]))
}

fn locale_names(lcid: u32, has_variants: bool) -> Option<(String, String)> {
    let mut locale = [0u16; 85];
    // SAFETY: locale is writable for 85 UTF-16 units and LCIDToLocaleName accepts that size.
    let len = unsafe { LCIDToLocaleName(lcid, Some(&mut locale), 0) };
    if len <= 0 {
        return None;
    }
    let locale_name = PCWSTR(locale.as_ptr());
    let english = locale_string(locale_name, LOCALE_SENGLISHLANGUAGENAME)?;
    let native = locale_string(locale_name, LOCALE_SNATIVELANGUAGENAME)?;
    let english = if has_variants {
        let display = locale_string(locale_name, LOCALE_SPARENT)
            .filter(|parent| {
                parent
                    .split_once('-')
                    .is_some_and(|(_, script)| script.chars().count() == 4)
            })
            .and_then(|parent| {
                let parent: Vec<u16> = parent.encode_utf16().chain(std::iter::once(0)).collect();
                locale_string(PCWSTR(parent.as_ptr()), LOCALE_SENGLISHDISPLAYNAME)
            })
            .or_else(|| locale_string(locale_name, LOCALE_SENGLISHDISPLAYNAME));
        display.unwrap_or(english)
    } else {
        english
    };
    Some((english, native))
}

fn language_label(lcid: u32, has_variants: bool) -> String {
    let Some((english, native)) = locale_names(lcid, has_variants) else {
        return format!("Language {lcid}");
    };
    if native.to_lowercase() == english.to_lowercase() {
        english
    } else {
        format!("{native} - {english}")
    }
}

fn has_primary_variants(lcids: &[u32], lcid: u32) -> bool {
    let primary = lcid & 0x3ff;
    lcids
        .iter()
        .any(|other| *other != lcid && (*other & 0x3ff) == primary)
}

fn registry_language() -> Option<String> {
    let key = windows_registry::LOCAL_MACHINE
        .options()
        .wow64_32()
        .open(r"Software\Rainmeter")
        .ok()?;
    String::try_from(key.get_value("Language").ok()?).ok()
}

fn requested_language(settings: &GlobalSettings) -> u32 {
    if !settings.language.trim().is_empty() {
        return settings.language.trim().parse().unwrap_or(0);
    }
    if let Some(raw) = registry_language() {
        return raw.trim().parse().unwrap_or(0);
    }
    // SAFETY: GetUserDefaultUILanguage takes no arguments and returns the process user UI LCID.
    unsafe { GetUserDefaultUILanguage() as u32 }
}

fn state() -> &'static RwLock<Catalog> {
    static STATE: OnceLock<RwLock<Catalog>> = OnceLock::new();
    STATE.get_or_init(|| RwLock::new(Catalog::load(&language_dirs(), 1033)))
}

pub fn refresh() {
    let settings = GlobalSettings::load();
    let catalog = Catalog::load(&language_dirs(), requested_language(&settings));
    *state().write().unwrap_or_else(|error| error.into_inner()) = catalog;
}

pub fn lcid() -> u32 {
    state()
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .lcid
}

pub fn is_rtl() -> bool {
    state()
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .rtl
}

pub fn current_name() -> String {
    state()
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .name
        .clone()
}

pub fn text(id: u32) -> String {
    state()
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .strings
        .get(&id)
        .cloned()
        .unwrap_or_default()
}

fn substitute(mut value: String, args: &[&str]) -> String {
    for (index, arg) in args.iter().enumerate() {
        value = value.replace(&format!("%{}", index + 1), arg);
        value = value.replace(&format!("{{{index}}}"), arg);
    }
    value
}

pub fn format(id: u32, args: &[&str]) -> String {
    substitute(text(id), args)
}

fn available_lcids(dirs: &[PathBuf]) -> Vec<u32> {
    let mut lcids = HashSet::from([1033, 1041]);
    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("rmlang"))
            {
                continue;
            }
            if let Some(lcid) = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .and_then(|stem| stem.parse::<u32>().ok())
                .filter(|lcid| *lcid != 0)
            {
                lcids.insert(lcid);
            }
        }
    }
    let mut lcids: Vec<u32> = lcids.into_iter().collect();
    lcids.sort_unstable();
    lcids
}

pub fn available() -> Vec<LanguageInfo> {
    let lcids = available_lcids(&language_dirs());
    let mut languages = lcids
        .iter()
        .map(|&lcid| LanguageInfo {
            lcid,
            name: language_label(lcid, has_primary_variants(&lcids, lcid)),
        })
        .collect::<Vec<_>>();
    languages.sort_by_cached_key(|language| language.name.to_lowercase());
    languages
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rmlang(rtl: bool, entries: &[(u32, &str)]) -> Vec<u8> {
        let mut bytes = b"RMLANG".to_vec();
        bytes.push(1);
        bytes.push(u8::from(rtl));
        bytes.extend_from_slice(&60u16.to_le_bytes());
        bytes.extend_from_slice(&65u16.to_le_bytes());
        for (id, value) in entries {
            let units = value.encode_utf16().collect::<Vec<_>>();
            bytes.extend_from_slice(&id.to_le_bytes());
            bytes.extend_from_slice(&(units.len() as u32).to_le_bytes());
            for unit in units {
                bytes.extend_from_slice(&unit.to_le_bytes());
            }
            bytes.extend_from_slice(&0u16.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn rmlang_loads_rainmeter_strings_and_merges_english_fallback() -> Result<(), &'static str> {
        let dir = tempfile::tempdir().map_err(|_| "tempdir")?;
        let bytes = rmlang(false, &[(id::SAVE, "Enregistrer"), (id::CLOSE, "Fermer")]);
        fs::write(dir.path().join("1036.rmlang"), bytes).map_err(|_| "write")?;
        let catalog = Catalog::load(&[dir.path().to_path_buf()], 1036);
        assert_eq!(catalog.lcid, 1036);
        assert!(!catalog.rtl);
        assert_eq!(
            catalog.strings.get(&id::SAVE).map(String::as_str),
            Some("Enregistrer")
        );
        assert_eq!(
            catalog.strings.get(&id::MANAGE).map(String::as_str),
            Some("Manage")
        );
        Ok(())
    }

    #[test]
    fn rmlang_rtl_header_flag_is_loaded() -> Result<(), &'static str> {
        let dir = tempfile::tempdir().map_err(|_| "tempdir")?;
        let bytes = rmlang(true, &[(id::SAVE, "שמור"), (id::CLOSE, "סגור")]);
        fs::write(dir.path().join("1037.rmlang"), bytes).map_err(|_| "write")?;
        let catalog = Catalog::load(&[dir.path().to_path_buf()], 1037);
        assert_eq!(catalog.lcid, 1037);
        assert!(catalog.rtl);
        assert_eq!(
            catalog.strings.get(&id::SAVE).map(String::as_str),
            Some("שמור")
        );
        assert_eq!(
            catalog.strings.get(&id::MANAGE).map(String::as_str),
            Some("Manage")
        );
        Ok(())
    }

    #[test]
    fn missing_language_falls_back_to_english_and_1041_uses_japanese_builtin() {
        let catalog = Catalog::load(&[], 2052);
        assert_eq!(catalog.lcid, 1033);
        assert!(!catalog.rtl);
        assert_eq!(
            catalog.strings.get(&id::SAVE).map(String::as_str),
            Some("Save")
        );
        let catalog = Catalog::load(&[], 1041);
        assert_eq!(catalog.lcid, 1041);
        assert!(!catalog.rtl);
        assert_eq!(
            catalog.strings.get(&id::SAVE).map(String::as_str),
            Some("保存")
        );
    }

    #[test]
    fn missing_language_file_uses_1033_rmlang_when_available() -> Result<(), &'static str> {
        let dir = tempfile::tempdir().map_err(|_| "tempdir")?;
        let bytes = rmlang(false, &[(id::SAVE, "Installed Save")]);
        fs::write(dir.path().join("1033.rmlang"), bytes).map_err(|_| "write")?;
        let catalog = Catalog::load(&[dir.path().to_path_buf()], 2052);
        assert_eq!(catalog.lcid, 1033);
        assert!(!catalog.rtl);
        assert_eq!(
            catalog.strings.get(&id::SAVE).map(String::as_str),
            Some("Installed Save")
        );
        Ok(())
    }

    #[test]
    fn malformed_rmlang_is_rejected() {
        assert!(parse_rmlang(b"RMLANG").is_err());
        let mut bytes = rmlang(false, &[(id::SAVE, "Save")]);
        bytes.pop();
        assert!(parse_rmlang(&bytes).is_err());
    }

    #[test]
    fn format_replaces_percent_and_braced_placeholders() {
        assert_eq!(
            substitute("%1 and {0} / %2".to_owned(), &["one", "two"]),
            "one and one / two"
        );
    }

    #[test]
    fn builtin_english_and_japanese_tables_cover_the_same_ids() {
        let english = ENGLISH.iter().map(|(id, _)| *id).collect::<HashSet<_>>();
        let japanese = JAPANESE.iter().map(|(id, _)| *id).collect::<HashSet<_>>();
        assert_eq!(english, japanese);
        assert!(ENGLISH.iter().all(|(_, value)| !value.is_empty()));
        assert!(JAPANESE.iter().all(|(_, value)| !value.is_empty()));
    }
}
