# Reviewing a launch

Read the [security policy](../SECURITY.md) for the threat model.

1. Inspect the selected revision, scripts, Dockerfile, environment and service evidence. Review the full source before trusting a dependency or a migration.
2. Prefer disposable infrastructure for unfamiliar code. Use a separate Linux VM for untrusted workloads. Do not expose host credentials, home directories or the Docker socket.
3. Review the build network separately from runtime networking. Package installation and image pulls can use the network. The runtime network is an internal Docker bridge. The HTTP relay publishes on 127.0.0.1. Database ports stay internal.
4. Review the requested values. Application code can access every supplied variable. Use unique local values. Service admin credentials remain in the corresponding service container and OS credential store.
5. Check the migration target and take backups before approving database changes. Command filtering cannot determine what a script will do.
6. Stop a deployment to preserve its configuration. Removing it also removes the application container's writable layer. Persistent volumes are retained unless separately confirmed for purge.

Labels identify resources by deployment and operation. Service resources have an additional provider label. Capsule checks ownership before mutation. Anyone with access to the Docker daemon can read environment variables and modify resources, including their labels.
