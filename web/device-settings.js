// The settings the device's web UI and plugins can see and change (/api/settings),
// kept in the settings file on the emulated card. Loaded into worker.js.
'use strict';

const HOME_ACTIONS = ['Home', 'Ignore', 'Page Turn', 'Refresh Screen', 'Links and Footnotes', 'Confirm', 'CrossPoint Sync',
  'Bookmark', 'Dictionary', 'Reader Menu', 'Toggle Frontlight', 'Create Clipping', 'Browse Files'];

// key: [name, category, kind], from CrossPoint's src/SettingsList.cpp and its English
// texts, at commit 9424a2d664a04891c892a7151c8ec06388dba65c. No kind is an on/off setting, a list
// has a name for each value, and a function returns {options, get, set} for those
// whose list position is not what the file stores. The ones the settings file
// lacks (another version or board) are left out of the answer.
const SETTINGS = {
  sleepScreen: ['Sleep Screen', 'Display', ['Dark', 'Light', 'Custom', 'Cover', 'Cover + Custom', 'None', 'Quick Resume', 'Transparent', 'Cover + Transparent']],
  sleepScreenCoverMode: ['Sleep Screen Cover Mode', 'Display', ['Fit', 'Crop']],
  sleepScreenCoverFilter: ['Sleep Screen Cover Filter', 'Display', ['None', 'Contrast', 'Inverted']],
  quickResumeSleepScreen: ['Quick Resume on Auto-Sleep', 'Display'],
  hideBatteryPercentage: ['Hide Battery %', 'Display', ['Never', 'In Reader', 'Always']],
  refreshFrequency: ['Refresh Frequency', 'Display', ['1 page', '5 pages', '10 pages', '15 pages', '30 pages', 'Never']],
  uiTheme: ['UI Theme', 'Display', ['Classic', 'Lyra', 'Lyra Extended', 'RoundedRaff', 'Cover Grid']],
  frontlightRestoreOnWake: ['Restore Light on Wake', 'Display'],
  screenInverted: ['Night Mode', 'Display'],
  fontFamily: ['Reader Font Family', 'Reader', fontFamilyOptions],
  fontSize: ['Reader Font Size', 'Reader', fontSizeOptions],
  lineHeight: ['Line Spacing', 'Reader', ['0%', '+10%', '+20% (Default)', '+30%', '+45%', '+60%', '+75%']],
  wordSpacing: ['Word Spacing', 'Reader', { min: 50, max: 200, step: 25 }],
  characterSpacing: ['Character Spacing', 'Reader', ['-2 px', '-1 px', '0 px', '+1 px', '+2 px']],
  screenMargin: ['Screen Margin', 'Reader', { min: 5, max: 40, step: 5 }],
  paragraphAlignment: ['Paragraph Alignment', 'Reader', ['Justify', 'Left', 'Center', 'Right', 'Book\'s Style']],
  embeddedStyle: ['Embedded Style', 'Reader'],
  publisherFonts: ['Publisher Fonts', 'Reader', ['Off', 'Ignore Body Font', 'All Text']],
  focusReadingEnabled: ['Focus Reading', 'Reader'],
  hyphenationEnabled: ['Hyphenation', 'Reader'],
  orientation: ['Reading Orientation', 'Reader', ['Portrait', 'Landscape CW', 'Portrait 180°', 'Landscape CCW']],
  extraParagraphSpacing: ['Extra Paragraph Spacing', 'Reader'],
  paragraphIndentSpaces: ['Paragraph Indentation', 'Reader', { min: 0, max: 5, step: 1 }],
  textAntiAliasing: ['Text Anti-Aliasing', 'Reader'],
  imageRendering: ['Images', 'Reader', ['Display', 'Placeholder', 'Suppress', 'Black & White']],
  readerMenuStyle: ['Reader Menu Style', 'Reader', ['List', 'Toolbar']],
  vocabularyHistoryEnabled: ['Save Vocabulary Lookups', 'Reader'],
  sideButtonLayout: ['Layout (reader only)', 'Controls', ['Prev/Next', 'Next/Prev', 'Disabled', 'Next/Next', 'Prev/Prev']],
  touchReaderControls: ['Touch controls while reading', 'Controls'],
  pageTurnGesture: ['Next Page', 'Controls', ['Tap & Swipe', 'Tap Only', 'Swipe Only', 'Inverted Tap', 'Disabled']],
  previousPageGesture: ['Previous Page', 'Controls', ['Tap & Swipe', 'Tap Only', 'Swipe Only', 'Inverted Tap', 'Disabled']],
  edgeLightSwipes: ['Edge Swipes for Light', 'Controls'],
  tapForReaderMenu: ['Show Reader Menu', 'Controls', ['Off', 'Tap', 'Swipe Up']],
  frontButtonFollowOrientation: ['Orient Front Buttons', 'Controls'],
  sideButtonFollowOrientation: ['Orient Side Buttons', 'Controls'],
  longPressButtonBehavior: ['Long-Press Button Behavior', 'Controls', ['Off', 'Chapter Skip', 'Orientation Change']],
  longPressMenuFunction: ['Menu long press', 'Controls', longPressMenuOptions],
  doublePwrBtn: ['Double click', 'Controls', () => powerButtonOptions(true)],
  shortPwrBtn: ['Short click', 'Controls', () => powerButtonOptions(false)],
  tiltPageTurn: ['Tilt Page Turn', 'Controls', ['Off', 'Normal', 'Inverted']],
  backShortToFileBrowser: ['Short Back to File Browser', 'Controls'],
  sleepTimeoutMinutes: ['Time to Auto-Sleep', 'System', { min: 1, max: 31, step: 1 }],
  showHiddenFiles: ['Show Hidden Files', 'System'],
  showFileExtensions: ['Show File Extensions', 'System'],
  libraryUseMetadata: ['Use Book Metadata', 'System'],
  libraryRecentOpenedOnly: ['Hide New Files in Recent', 'System'],
  removeReadBooksFromRecents: ['Clear Read Books from Recent List', 'System'],
  moveFinishedToReadFolder: ['Move Finished Books to Read Folder', 'System'],
  opdsDownloadFolder: ['Download folder', '', 'string'],
  opdsFilenameFormat: ['Filename format', '', ['Author - Title', 'Title - Author', 'Title', 'Server Filename']],
  frontlightBrightness: ['Brightness', 'Frontlight', { min: 0, max: 100, step: 5 }],
  frontlightWarmth: ['Warmth', 'Frontlight', { min: 0, max: 100, step: 5 }],
  frontlightOn: ['Frontlight', 'Frontlight'],
  statusBarChapterPageCount: ['Chapter Page Count', 'Customise Status Bar'],
  statusBarBookProgressPercentage: ['Book Progress Percentage', 'Customise Status Bar'],
  statusBarProgressBar: ['Progress Bar', 'Customise Status Bar', ['Book', 'Chapter', 'Hide']],
  statusBarProgressBarThickness: ['Progress Bar Thickness', 'Customise Status Bar', ['Thin', 'Medium', 'Thick']],
  statusBarTitle: ['Title', 'Customise Status Bar', ['Book', 'Chapter', 'Hide']],
  statusBarBattery: ['Battery', 'Customise Status Bar'],
  xtcStatusBarMode: ['XTC Status Bar', 'Customise Status Bar', ['Hide', 'Bottom', 'Top']],
  statusBarClock: ['Clock', 'Customise Status Bar', ['Hide', 'Right', 'Left']],
  clockFormat: ['Clock Format', 'Customise Status Bar', ['24-hour', '12-hour']],
  clockDst: ['Daylight Saving', 'Customise Status Bar', ['Auto', 'On', 'Off']],
  clockShowHeader: ['Show in Header', 'Customise Status Bar'],
  clockHasBeenSynced: ['Clock Synced', 'Customise Status Bar'],
  homeButtonTapAction: ['Tap', 'Controls', HOME_ACTIONS],
  homeButtonDoubleTapAction: ['Double Tap', 'Controls', HOME_ACTIONS],
  homeButtonLongPressAction: ['Long Press', 'Controls', HOME_ACTIONS],
};
// In the file on both boards, but shown only on the one that has the hardware.
const CLASSIC_ONLY = /^(tiltPageTurn|longPressMenuFunction)$/;
const PRO_ONLY = /^(frontlight\w+|edgeLightSwipes)$/;
// Never offered: internal, or stored in a way that isn't clear from the value.
const NOT_FOR_WEB = /^(fontSize|fontFamily|\w+FontFamilyName|dictionaryName|pluginsEnabled|pluginHubPromptHidden|language|clockUtcOffsetQ|clockTimezone)$|_obf$/;

const isX4Pro = () => x.xt_board() === 1;

// Options whose stored values are not 0, 1, 2, ...
function mapped(key, list) {
  return {
    options: list.map(o => o[0]),
    get: (s) => Math.max(0, list.findIndex(o => o[1] === s[key])),
    set: (s, i) => { s[key] = list[i][1]; },
  };
}
function powerButtonOptions(double) {
  const list = [['Ignore', 0], ['Sleep', 1], ['Page Turn', 2], ['Refresh Screen', 3], ['Links and Footnotes', 4],
    isX4Pro() ? ['Confirm', 5] : ['Create Clipping', 6]];
  if (double && isX4Pro()) list.push(['Frontlight', 10]);
  return mapped(double ? 'doublePwrBtn' : 'shortPwrBtn', list);
}
function longPressMenuOptions() {
  return mapped('longPressMenuFunction',
    [['CrossPoint Sync', 0], ['Disabled', 1], ['Bookmark', 2], ['Dictionary', 3], ['Create Clipping', 5], ['Links and Footnotes', 6]]);
}
function fontFamilyOptions() {
  const names = fontFamilies().map(f => f.name);
  return {
    options: ['Noto Sans', ...names],
    get: (s) => names.indexOf(s.sdFontFamilyName) + 1,
    set: (s, i) => { if (i) s.sdFontFamilyName = names[i - 1]; else delete s.sdFontFamilyName; },
  };
}
function fontSizeOptions(settings) {
  const family = fontFamilies().find(f => f.name === settings.sdFontFamilyName);
  const sizes = !family ? [12, 14, 16, 18] : family.sizes[0] ? family.sizes : Array.from({ length: 15 }, (_, i) => i + 8);
  const off = (size, s) => Math.abs(size - s.fontSize);
  return {
    options: sizes.map(s => `${s} pt`),
    get: (s) => sizes.reduce((best, size, i) => (off(size, s) < off(sizes[best], s) ? i : best), 0),
    set: (s, i) => { s.fontSize = sizes[i]; },
  };
}

// The settings as /api/settings lists them, each with a set(settings, value)
// that returns whether it took the value.
function webSettings(settings) {
  const list = [];
  const number = (min, max, set) => (s, v) => {
    v = Number(v);
    if (!Number.isInteger(v) || v < min || v > max) return false;
    set(s, v);
    return true;
  };
  for (const [key, [name, category, kind]] of Object.entries(isCrossPoint ? SETTINGS : {})) {
    if (!(key in settings) || (isX4Pro() ? CLASSIC_ONLY : PRO_ONLY).test(key)) continue;
    const entry = { key, name, ...(category && { category }), value: settings[key] };
    const store = (s, v) => { s[key] = v; };
    if (!kind) Object.assign(entry, { type: 'toggle', set: number(0, 1, store) });
    else if (kind === 'string') {
      const fits = (v) => typeof v === 'string' && enc.encode(v).length < 64 && !v.includes('\0');
      Object.assign(entry, { type: 'string', set: (s, v) => fits(v) && (store(s, v), true) });
    } else if (kind.max) Object.assign(entry, { type: 'value', ...kind, set: number(kind.min, kind.max, store) });
    else {
      const { options, get, set } = typeof kind === 'function' ? kind(settings) : { options: kind, get: () => settings[key], set: store };
      Object.assign(entry, { type: 'enum', options, value: get(settings), set: number(0, options.length - 1, set) });
    }
    list.push(entry);
  }
  // The others are listed with what the file holds. The page only shows those
  // with a category: for a fork that is all of them, since its options can differ.
  const known = isCrossPoint ? SETTINGS : {};
  for (const [key, value] of Object.entries(settings)) {
    if (key in known || NOT_FOR_WEB.test(key) || !/^(number|string)$/.test(typeof value)) continue;
    list.push({
      key, name: key, value, ...(!isCrossPoint && { category: 'Settings file (stored values)' }),
      ...(typeof value === 'string' ? { type: 'string' } : { type: 'value', min: 0, max: 65535, step: 1 }),
      set: (s, v) => typeof v === typeof value && (s[key] = v, true),
    });
  }
  return list;
}
