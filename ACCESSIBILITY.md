# Accessibility in WattPulse

WattPulse uses Vietnamese interface labels. This guide includes the labels you
will see in the app and explains how to report a barrier.

## Adjust the display

- **Theme** — In Settings (*Cài đặt*), find **Giao diện và hệ thống**.
  Under **Chủ đề hiển thị**, choose **Sáng** (light) or **Tối** (dark).
- **Motion** — Enable reduced motion in your operating system to shorten
  dashboard CSS animations and transitions. Some animations may still play,
  especially in the native Windows floating display (HUD).
- **Windows HUD** — Press `Ctrl+Shift+W` to hide the HUD if it covers content
  or distracts you. Press the shortcut again to bring it back.

## Navigate the dashboard

Use `Tab` and `Shift+Tab` to move between focusable controls. Look for an
outline around the focused control. Press `Enter` or `Space` to activate a
focused button. Press `Esc` to close a popover or dismissible dialog.

The Windows HUD uses native controls and drawing, while the Linux and macOS
HUDs use a web view. Keyboard and screen reader behavior can vary between
these surfaces. Full screen reader compatibility has not been verified.

## Report an accessibility barrier

[Open a bug report](https://github.com/Kazuken123/WattPulse/issues/new?template=bug_report.yml)
and mention accessibility in the title. In the description, include what
you were trying to do, where you got stuck, and what you expected to happen.
If relevant, include your assistive technology, display scaling, theme, or
the exact keys you pressed.

A text description is enough. GitHub issues are public, so remove personal
details, application history, and credentials from any attachments.

## Checklist for contributors

When [contributing a UI change](CONTRIBUTING.md), check the affected workflow.

- Complete it using only the keyboard. Check focus order, visible focus,
  and where focus returns after a dialog closes.
- Use a screen reader to check control names, values, and states. Make sure
  live power updates do not interrupt navigation.
- Provide text equivalents for chart values and alerts. Include units and
  distinguish estimated power from measured wall power without relying on color.
- Test both themes, increased display scaling, and reduced motion. For HUD
  changes, record which operating systems you tested.
