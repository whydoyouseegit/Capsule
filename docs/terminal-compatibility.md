# Terminal compatibility

Capsule uses Ratatui and Crossterm. Use an interactive terminal with cursor addressing, an alternate screen and keyboard input. The working area requires **80 columns and 20 rows**. A wider window makes room for extra metrics, the Intelligence inspector and split diffs. Use `Ctrl+P` for the command palette or `Tab` for completions on Home.

```sh
cap --classic
cap config icons unicode
cap ui --no-animation --no-mouse
cap ui --no-color
cap ui --theme monochrome
cap run . --ui
```

The last command opens Applications after readiness. Exiting Command Center keeps the instance running. Use `cap stop NAME` when done. A launch with `--ui` requires one persistent foreground workflow and cannot be combined with `--json`, `--dry-run`, `--ephemeral`, `--detach`, `--all` or `--patch-only`.

## Choosing a terminal

| Environment | Guidance |
| --- | --- |
| Windows Terminal | Start a PowerShell or Command Prompt tab and run `cap ui`. For key or mouse problems, try an updated terminal with mouse capture disabled. |
| Linux and macOS | Run from a terminal in Bash, Zsh, Fish or another interactive shell. Ensure the terminal and font use UTF-8. |
| SSH and terminal multiplexers | Allocate a pseudo-terminal, check the reported size and disable mouse capture if the outer terminal intercepts events. Docker, local files and credential storage belong to the machine running Capsule. |
| CI, redirected input or output | Automatic startup is suppressed when `CI` is set or either stream is redirected. Use commands like `cap doctor --json`. |

Windows ConPTY can translate control characters using the active keyboard layout. Capsule recognizes the Russian physical-key equivalents of `Ctrl+C`, `Ctrl+P`, `Ctrl+J`, `Ctrl+U`, `Ctrl+L`, `Ctrl+R`, `Ctrl+O`, `Ctrl+Y` and `Ctrl+T`. Literal text and paste keep their original characters. Use the English layout for unmodified letter shortcuts.

Scripts launched inside an existing terminal may inherit both terminal streams. Use a specific subcommand, `--classic` or `--json` when writing automation. The no-argument session also skips automatic startup under `TERM=dumb`.

## If the display looks wrong

- **Garbled glyphs.** Use ASCII mode under Settings or set `CAPSULE_ASCII=1` for the process. A terminal reporting `TERM=dumb` also triggers ASCII rendering. Keep UTF-8 available when reviewing non-ASCII source, paths or prompts.
- **Hard-to-read colors.** Use Settings to select color depth or change theme. `NO_COLOR`, `--no-color` and the monochrome theme disable palette colors. Cursor and screen-control sequences are still required.
- **Unwanted pointer capture.** Start with `--no-mouse`. Keyboard navigation works independently of mouse support. Selecting text, clipboard shortcuts and key combinations can depend on the terminal host.
- **Newlines submit instead.** Some terminals send identical codes for shifted and unmodified Enter. Try `Ctrl+J`, `Alt+Enter` or bracketed paste. Enter in a question opens the disclosure review.
- **Slow remote sessions.** Disable animation and adjust refresh in Settings. Measurements and progress still reflect live operations.
- **Interrupted session.** Use `Ctrl+C` for an active job and allow cleanup to finish. Normal exits restore terminal modes. If the process is forcibly killed, reopen the terminal if input or cursor behavior is abnormal. Check `cap ls` before restarting work.

See [Command Center](tui.md) and [keyboard shortcuts](keyboard-shortcuts.md).
