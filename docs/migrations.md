# Database migrations

Inspect the tool and command before execution. Capsule checks for Prisma migration directories, Drizzle configuration, Knex, Sequelize CLI, TypeORM data sources, Alembic, Django migrations and SQLx project markers. Detection does not install a CLI or infer a schema reset.

```sh
cap run ./tests/fixtures/prisma --db postgres --migrate -d
cap migrate status prisma-postgres
cap migrate prisma-postgres
```

During launch, a prompt defaults to No. Only an affirmative answer or explicit --migrate can start a migration. --yes does not approve it. Pass --no-migrations to suppress the prompt. The standalone command requests confirmation again. Status reports Capsule's last recorded attempt. Consult the tool itself for detailed schema history.

A job uses a temporary non-root container, the built application image, its restricted network and only managed database bindings. The image must already contain the executable. Commands run directly without a host shell. Capsule refuses external targets, multiple SQL targets, known destructive operations and commands that would fetch missing tools. Use forward migrations. This filter cannot audit arbitrary scripts or SQL. A job with database access can permanently change its data.

For a custom command include a version 2 section.

```yaml
migrations:
  command: python scripts/apply_migrations.py
```

The previous example requires that file inside the image. Capsule stops after one failed attempt, cleans the job and keeps persistent database volumes. Do not retry until you have checked the actual database state. Capsule cannot reverse partially applied changes.
