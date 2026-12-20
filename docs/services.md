# Managed services

Use `cap inspect . --verbose` to see the files and dependency names behind a recommendation. Capsule distinguishes Confirmed, High, Medium, Low and Unknown confidence. Direct runtime clients, framework dialects and explicit service definitions carry more weight than development dependencies. An unqualified DATABASE_URL leaves the database type unknown. README mentions and test imports cannot trigger provisioning.

```sh
cap run ./examples/fastapi-postgres --db postgres --db-version 17 --redis -d
cap services fastapi-postgres
cap service status fastapi-postgres postgres
cap service connect fastapi-postgres postgres
cap service logs fastapi-postgres redis
cap restart fastapi-postgres
```

With a terminal, choose a managed provider, supply a connection, configure variables manually or skip a detected service. Existing runtime values take precedence over inferred suggestions. Explicit managed bindings that conflict with an import are rejected. The internal bridge restricts connectivity to external databases. Supplying a URL does not change networking.

`--auto-services` selects unambiguous High or Confirmed detections. Configured services are explicit requests. `--no-services` disables provisioning, including configured services. Supply any required values yourself. Use `--service postgres:17 --service redis:7` for explicit versions. Each application supports one database and one cache.

| Provider | Versions, default first | Internal port | Default variable | Persistent data path |
| --- | --- | --- | --- | --- |
| PostgreSQL | 17, 16, 15 | 5432 | DATABASE_URL | /var/lib/postgresql/data |
| Redis | 7, 7.4 | 6379 | REDIS_URL | /data |
| MySQL | 8.4, 8.0 | 3306 | MYSQL_URL | /var/lib/mysql |
| MariaDB | 11.4, 10.11 | 3306 | MARIADB_URL | /var/lib/mysql |
| MongoDB | 8.0, 7.0 | 27017 | MONGODB_URI | /data/db |
| Valkey | 8, 7.2 | 6379 | VALKEY_URL | /data |

PostgreSQL and Redis use Alpine image variants. MongoDB uses the mongo image. Valkey uses valkey/valkey. Provider version tags receive upstream patch updates. All service ports stay inside the deployment network. Each service receives one CPU, 1 GiB and 256 PIDs. Capsule authenticates with the generated app identity before starting the application. PostgreSQL gives capsule_app ownership of the application database without superuser, role creation or database creation privileges. MySQL and MariaDB use their image initialization routines with a separate application user. Redis and Valkey require authentication.

## Management

`cap service <action> NAME SERVICE` accepts status, start, stop, restart, logs, connect, shell, add and remove. Use the lowercase provider name. Add accepts a version suffix. Add and remove replace the app container to update its environment. A required binding must remain satisfiable. Service connect opens the native console in the container. Non-interactive output gives the command to run in a terminal. Storage is measured using du in running containers and can be unavailable.

Instance start waits for every managed service. Stop shuts down the app before the services. Restart reuses container configuration, data and passwords. Environment edits retain the service network. Data volumes persist by default. Set persistent to false for an anonymous volume discarded on container removal.

`cap remove NAME` and `cap service remove NAME SERVICE` preserve named volumes. `cap remove NAME --purge-data` requires separate confirmation listing the volumes, even with --yes. Purge while the instance still exists. Keep a database backup before removing an instance. A new run with the same name receives a fresh identity. Retained volumes are for manual recovery and are never silently reattached.

## Compose

One application can use depends_on with a list of managed, pinned, image-only services. See [the fixture](../tests/fixtures/compose-services/compose.yaml). Capsule translates those definitions to providers and aliases. The original service is not started a second time. Remove database ports, commands, embedded credentials and mount directives. Capsule refuses unsupported fields. Existing external volumes are never imported.
