// Loaded into KWin (see sync_kwin_script): Wayland apps can't place their own windows.
// Same rules as place_at_focus() in placement.rs, without the text caret, which KWin doesn't tell.
// Works with the script API of Plasma 6 and 5.27.
const APP_ID = "@APP_ID@";
const GAP = 12;
let last = null; // the window the user was in before the panel opened

function ours(w) {
    return String(w.resourceClass).toLowerCase().indexOf(APP_ID) === 0;
}

function activated(w) {
    if (w && !ours(w)) {
        last = w;
    }
}

function removed(w) {
    if (w === last) {
        last = null;
    }
}

function added(w) {
    // Not the ".welcome" and ".reopen" windows, those have their own rules.
    if (String(w.resourceClass).toLowerCase() !== APP_ID) {
        return;
    }
    const size = w.frameGeometry;
    const mouse = workspace.cursorPos;
    const win = last && !last.minimized ? last.frameGeometry : null;
    const inside = !win || (mouse.x >= win.x && mouse.y >= win.y && mouse.x < win.x + win.width && mouse.y < win.y + win.height);
    // The window rule opened the panel under the mouse, so its own screen is the mouse's.
    const area = workspace.clientArea(KWin.PlacementArea, inside ? w : last);
    let x, y;
    if (inside) {
        x = mouse.x;
        y = mouse.y >= area.y + area.height / 2 ? mouse.y - GAP - size.height : mouse.y + GAP;
    } else {
        x = win.x + (win.width - size.width) / 2;
        y = win.y + (win.height - size.height) / 2;
    }
    w.frameGeometry = {
        x: Math.round(Math.max(area.x, Math.min(x, area.x + area.width - size.width))),
        y: Math.round(Math.max(area.y, Math.min(y, area.y + area.height - size.height))),
        width: size.width,
        height: size.height,
    };
}

activated(workspace.activeWindow || workspace.activeClient);
(workspace.windowActivated || workspace.clientActivated).connect(activated);
(workspace.windowRemoved || workspace.clientRemoved).connect(removed);
(workspace.windowAdded || workspace.clientAdded).connect(added);
