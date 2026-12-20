# Keyboard shortcuts

Use lowercase letters unless a modifier is shown. The Home prompt accepts normal text, including numbers. Editors, previews, menus and confirmation prompts take priority over screen shortcuts.

## Home

| Key | Action |
| --- | --- |
| `/`, `@`, `?` | Browse commands, mention a project, show shortcuts from an empty prompt |
| `Ctrl+P`, `Ctrl+R` | Open the command palette or search session history |
| `Up`, `Down` | Navigate suggestions, move between input lines or recall history at an edge |
| `Tab`, `Enter`, `Esc` | Complete text, select or submit, close suggestions |
| `Left`, `Right` | Move by grapheme. Hold `Ctrl` or `Alt` to move by word. |
| `Home`, `End` | Go to a line boundary. Hold `Ctrl` to move to a boundary of the whole draft. |
| `Ctrl+Backspace` or `Ctrl+W` | Delete the previous word |
| `Ctrl+Delete` | Delete the next word |
| `Ctrl+U` | Clear the input |
| `Shift+Enter`, `Alt+Enter`, `Ctrl+J` | Insert a line break when the terminal distinguishes the combination |
| `PgUp`, `PgDn` | Scroll the transcript or review |
| `Ctrl+O`, `Ctrl+Y`, `Ctrl+T` | Toggle result details, copy the last result, retry the last repeatable command |
| `Ctrl+L` | Clear the visible transcript. Session recall and saved AI history are separate. |
| `y`, `e`, `n` in launch review | Launch, edit configuration, cancel |
| `r`, `y`, `n` in AI review | Toggle full filtered context, send, decline |
| `Ctrl+C` | Cancel active work, dismiss a review, clear the draft or exit when idle |

Use `/exit` to leave Home. A pasted block stays in the editor when received as a paste event. Review it before pressing Enter. Submit slash commands one at a time.

## Management screens

| Key | Action |
| --- | --- |
| `0` | Return to Home |
| `1` through `9` | Dashboard, Applications, Services, Resources, Logs, Environment, Intelligence, Patches, Settings |
| `Tab` or `Shift+Tab` | Toggle the screen selector or open the highlighted screen |
| `Left`, `Right` | Focus navigation, open highlighted screen |
| `Up`, `Down`, `Enter` | Move and select |
| `[`, `]` | Previous or next application. In Patches, change the selected revision. |
| `Ctrl+P` | Find a command, then press Enter |
| `?` | Show help |
| `Esc` | Close the current overlay, clear a filter or return to Home |
| `q` | Quit outside an editor or modal |
| `Ctrl+C` | Request cancellation of active work, dismiss a dialog or exit when idle |
| `Ctrl+U` | Clear the current text field |

## Dashboard, Applications and Services

| Key | Action |
| --- | --- |
| `/`, `f`, `b` | Search, toggle running only, cycle sort order |
| `Enter` | Open Applications from Dashboard, application details or service connection information |
| `n` | Start the launch wizard or add a service on Services |
| `s`, `r` | Toggle start/stop, restart |
| `o`, `t` | Open the running app URL, request a container shell |
| `c` | Request a service client in Services |
| `i`, `x` | Inspect source, discover project tests |
| `d` | Diagnose the selection, or check the system without a selection |
| `l`, `e`, `a` | Logs, Environment, Intelligence |
| `Delete` | Request application or service removal, keeping persistent data |
| `Shift+P` | Applications only. Review a purge, confirm and type the application name |

In the wizard use `Enter` to select or edit, `Tab` to advance and `Esc` to step back. On Services, `Space` toggles a service, `v` changes the version and `p` toggles storage. Environment accepts `n`, `i`, `g`, `Enter` and `Delete`. On Review press `y` to launch. After failure press `l` for stages, `e` to edit, `r` to retry, `d` for diagnostics or `a` to open Intelligence.

## Resources and Logs

In Resources use `Up`/`Down` or `k`/`j` to switch targets. Press `Home` to return to the aggregate view. Use `+` and `-` to cycle between one, five, fifteen and sixty minutes.

| Logs key | Action |
| --- | --- |
| `/`, `r`, `x` | Text search, regular expression, clear filters |
| `l`, `c` | Cycle severity and source filters |
| `Space`, `f`, `u` | Pause/resume, follow latest, reconnect |
| `Up`, `Down`, `PgUp`, `PgDn`, `Home`, `End` | Move through matching lines |
| `e`, `Shift+E` | Jump to latest error, previous error |
| `t`, `w`, `j` | Toggle timestamps, line wrapping, compact JSON |
| `v` | Mark or release a selection anchor. Move to extend the range. |
| `y`, `o` | Copy selection, export filtered lines |
| `Shift+A` | Attach selected lines to an Intelligence draft for review |

## Environment and Settings

Environment uses `/` to filter, `n` to add, `Enter` to edit, `g` to generate a supported secret and `i` to import. Press `Delete` to stage removal or `u` to discard the selected edit. Use `h` for sources, `v` to validate and `w` to review replacement. `Shift+V` asks before briefly displaying a saved value. Avoid revealing values while streaming or sharing a terminal.

In Settings, `Enter` edits or toggles the selected preference and `d` runs system checks. When previewing themes use the arrows to compare, `Enter` to save and `Esc` to restore.

## Intelligence and Patches

| Intelligence key | Action |
| --- | --- |
| `f` | Choose a project with a saved failure |
| `i` or `Enter` | Compose a question for the active project |
| `Ctrl+J` or `Alt+Enter` | Insert a line break in a question |
| `Up`, `Down` | Recall questions while editing, otherwise scroll or select |
| `h`, `PgUp`, `PgDn`, `End` | Show oldest available history, scroll, return to latest |
| `a` | Choose guided analysis or request a configuration proposal |
| `p`, `m`, `l` | Choose provider, enter model ID, request a list of models |
| `Enter` in composer | Prepare a filtered context preview |
| `y`, `n` in preview | Send the reviewed data or decline |
| `Esc` | Leave editor, dismiss preview or cancel generation |
| `x` | Detach logs, otherwise ask to clear the current conversation |

| Patches key | Action |
| --- | --- |
| `f`, `g` | Choose saved failure, refresh |
| `[`, `]`, `,`, `.` | Previous patch, next patch, previous file, next file |
| `u`, `h`, `l` | Switch unified and wide split views, scroll left or right |
| `i`, `o` | Details, filtered original file |
| `a`, `v` | Apply to a private workspace, verify with Docker |
| `x`, `r` | Reject proposal, revert private workspace |
| `e`, `Shift+E` | Export patch, export the applied chain ending here |
| `y`, `n` | Confirm a reviewed operation or cancel |

See [Command Center](tui.md) for workflows and [terminal compatibility](terminal-compatibility.md) for key handling.
