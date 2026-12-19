# automate.md

Local application of the bevry-vibes skills [automate.md](https://github.com/bevry-vibes/skills/blob/main/automate.md) — see the upstream [local tweaks pattern](https://github.com/bevry-vibes/skills#local-tweaks-pattern).

## this project's tweaks

- The upstream automate.md targets macOS Accessibility, Automation, Screen Recording, and TCC permissions. Fedora Linux has no TCC; this project uses AT-SPI accessibility, X11, and the user's desktop settings instead.
- The safety and user-control cues still apply to any interactive desktop automation that may interfere with manual computer use: opening test windows, synthetic input, clipboard changes, temporary `gsettings` or accessibility changes, and screenshots.
- Before interactive desktop automation, play three warning sounds one second apart (`paplay /usr/share/sounds/freedesktop/stereo/bell.oga`) and speak an announcement with `spd-say -w "..."`. After automation, play `bell.oga` and `/usr/share/sounds/freedesktop/stereo/complete.oga`.
- Keep interactive automation short, stop if the user asks, print the restore command for any temporary setting or clipboard change, and restore it in a `finally` block.
- Prefer headless tests and isolated temporary directories (`IRIS_GTK_HOME`, `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `GSETTINGS_BACKEND=keyfile`) over touching the live desktop. Do not enable the Iris Quick Fix GNOME Shell extension or install shortcuts in the user's session unless asked.
