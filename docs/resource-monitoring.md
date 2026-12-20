# Resource monitoring and live logs

Open **Resources** from the Command Center. Up and Down move between the combined view, each application and its individual services. Press `a` or Home to see all running applications and services. Use `+` and `-` to change the window between 1 minute, 5 minutes, 15 minutes and 1 hour.

## Reading the graphs

The header shows host CPU and physical memory collected through sysinfo. Free space refers to the filesystem containing Capsule's data directory when the mount point can be identified. With Docker Desktop the host and the Linux VM can have different resource limits.

The remaining measurements come from inspection and one-shot Docker Stats requests for registered containers. Capsule checks deployment labels and container IDs before sampling. The combined view includes the application and managed services, excluding the relay. Each graph uses its own observed peak. Each horizontal position shows the largest value in that time slice so that brief spikes remain visible. Missing measurements appear as gaps or `--`. On wide terminals the table includes current, minimum, arithmetic mean and maximum values.

| Metric | Interpretation |
| --- | --- |
| CPU | Docker CPU time delta divided by system time delta, multiplied by the number of online CPUs. One busy core is about 100%. |
| Memory | Docker memory usage less inactive file cache where reported. |
| RX / TX | Receive and transmit byte rates summed over container interfaces. Traffic between two containers can contribute to both totals. |
| Read / Write | Block I/O byte rates from the container's cgroup. Some runtimes omit these fields. |
| PIDs | Docker's current task count. This can include threads. |

The CPU and memory limits come from the inspected host configuration. These metrics change color at 85% and 98% of a reported limit. **Storage** is a separate size measurement of the service data directory using Capsule's existing `du -sk` operation inside the managed service. It can be unavailable. Storage and free space refresh approximately every 30 seconds.

## Sampling, history and availability

The default refresh interval is one second. The background monitor bounds the number and duration of simultaneous Docker requests. When the UI falls behind, it receives the latest snapshot. Slow or unavailable Stats requests can leave gaps. Rates need two consecutive samples with the same container start time. Counters that go backwards are discarded for that interval. Stopped containers receive status checks without further Stats sampling.

History stays in memory for at most one hour, up to 7,201 measurements per target and 180,000 measurements shared across targets. Large registries can therefore have shorter histories. Closing Command Center ends the sampling session. The monitor also subscribes to Docker Events and keeps at most 100 matching lifecycle and health events. It excludes execution command strings and unrelated resources. This is a live view with possible gaps during disconnects.

If Docker stops responding, the monitor keeps the local registry and host metrics accessible. Container state becomes unknown. The monitor periodically retries the connection. Use `cap doctor` to investigate. Docker Desktop, WSL and engine settings stay unchanged.

## Viewing logs

Open **Logs** for an application or service. Capsule requests up to 400 recent records per container and follows stdout and stderr. Selecting a service initially filters to that source. The viewer merges streams in bounded batches ordered by Docker timestamp within each batch. Independent delivery can cause older records to arrive in later batches.

| Keys | Action |
| --- | --- |
| Up, Down, Page Up, Page Down, Home | Browse records while intake continues. |
| End or `f` | Resume following the newest matching record. |
| Space | Pause or resume intake. Bounded queues apply backpressure during a pause. |
| `/` or `r` | Filter by literal text or Rust regex, case insensitive. Enter applies, Ctrl+U clears input, Esc cancels. |
| `c`, `l`, `x` | Cycle source, cycle severity, clear filters. |
| `e`, `E` | Jump to the latest or previous error or fatal record. |
| `t`, `w`, `j` | Toggle timestamp, line wrapping and compact structured messages. |
| `n`, `p` | Read the next or previous page of a long wrapped record. |
| `v`, `y` | Mark a selection endpoint and move to extend the range. Copy the range or current line to the system clipboard. |
| `o` | Export all matching buffered records to a new file under `exports/` in Capsule's data directory. |
| Shift+A | Attach the selection to Intelligence for review, up to 32 KiB of complete lines. |
| `u` | Reconnect and load a fresh tail. Reopen Logs after replacing a container. |

JSON severity fields include `level`, `severity`, `levelname` and `log.level`. The compact view extracts `message`, `msg` or `event` when available. Plain text severity detection uses common level names. Search, copy and export use the whole sanitized record even when compact mode hides fields. Searches are limited to 256 bytes with a separate compiled regex size limit.

## Retention and disclosure

The viewer redacts known secret values from inspected container environments, common credential formats, sensitive JSON fields and recognized private keys before queueing records. Terminal control characters are removed. A fragmented line is assembled before redaction. Lines over 64 KiB are withheld. Displayed records are limited to 8 KiB each. A memory ring evicts the oldest records beyond 10,000 lines or 4 MiB of estimated entry storage. Leaving Logs discards the ring.

Redaction can miss unusual, encoded or split secrets. Review sensitive material before sharing it. Docker's original log storage, the system clipboard and explicitly exported files have their own retention. On Unix Capsule creates export files with owner-only permissions. Clipboard support depends on the platform and graphical session. Use export when the clipboard is unavailable. See [Privacy](privacy.md) before attaching logs to an AI request.
