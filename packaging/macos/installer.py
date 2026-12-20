from pathlib import Path

application = Path(defines["app"])
files = [str(application)]
symlinks = {"Applications": "/Applications"}
icon = str(application / "Contents" / "Resources" / "Frame.icns")
background = defines["background"]

format = defines.get("format", "UDZO")
default_view = "icon-view"
window_rect = ((200, 120), (705, 536))  # the picture plus the title bar
show_toolbar = False
show_status_bar = False
show_pathbar = False
show_tab_view = False
show_sidebar = False

icon_size = 128
text_size = 13
icon_locations = {
    application.name: (220, 205),
    "Applications": (485, 205),
}
