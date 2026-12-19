Patched copy of window_clipboard 0.5.1 (MIT, https://github.com/hecrj/window_clipboard).

Change: the Wayland backend (smithay-clipboard) is disabled, so iced creates no
wl_data_device. On KDE Plasma it crashed the whole Wayland connection
("not a valid new object id ..., message data_offer(n)") after a paste or two.
open-clipboard talks to the Wayland clipboard itself through data-control.
