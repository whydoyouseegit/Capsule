# Docker Desktop on Windows

The CLI, a running Desktop process and a named pipe can exist while the Linux engine is unavailable. Use these read-only PowerShell checks first.

```powershell
cap doctor
docker --version
docker compose version
docker context ls
docker desktop status
docker version
docker info --format '{{.OSType}}'
Get-Service -Name com.docker.service,WslService,LxssManager -ErrorAction SilentlyContinue
wsl --status
wsl --list --verbose
Get-CimInstance Win32_OptionalFeature -Filter "Name='VirtualMachinePlatform'" | Select-Object Name,InstallState
Get-CimInstance Win32_ComputerSystem | Select-Object HypervisorPresent
Get-CimInstance Win32_Processor | Select-Object VirtualizationFirmwareEnabled,VMMonitorModeExtensions,SecondLevelAddressTranslationExtensions
```

Cancel a hung probe with Ctrl+C. Some older versions lack the Desktop subcommand. A healthy local Desktop session returns a server section in `docker version` and `linux` from the last Docker command. Review any DOCKER_HOST and DOCKER_CONTEXT overrides before trusting the selected context.

## When the WSL 2 backend cannot start

1. Check [Microsoft's feature state definitions](https://learn.microsoft.com/en-us/windows/win32/cimwin32prov/win32-optionalfeature). State 1 means enabled and state 2 means disabled. An absent value or a permission error is inconclusive.
2. WSL 2 requires Virtual Machine Platform. If the feature is disabled, have an authorized administrator review [Microsoft's WSL installation instructions](https://learn.microsoft.com/en-us/windows/wsl/install-manual#step-3---enable-virtual-machine-feature). With approval, enable **Virtual Machine Platform** in Windows Features and restart Windows after saving work.
3. Recheck WSL status, start the installed Docker Desktop application normally and repeat the Docker checks. An idle distribution may be stopped. The Docker server response is the useful end-to-end check.
4. If WSL still reports missing virtualization, consult [WSL troubleshooting](https://learn.microsoft.com/en-us/windows/wsl/troubleshooting#installation-issues) with the machine administrator. Ask about nested virtualization on a VM. Processor flags alone can be misleading in the presence of a hypervisor.
5. If WSL is healthy, check Docker's selected Linux context, local named pipe permissions and Desktop diagnostics. Keep volumes, images, contexts and distributions intact.

Capsule does not enable features, modify firmware, switch Docker contexts or reset Desktop. Until the engine responds, use `cap ui`, `cap inspect ./examples/hello` or `cap run ./examples/hello --dry-run` for local work.
