# Patched copy of sqlx-postgres 0.9.0

This is the published crate `sqlx-postgres` 0.9.0 (MIT OR Apache-2.0, license files kept)
with one change. The workspace uses it through `[patch.crates-io]`.

## Why

sqlx sends `DateStyle=ISO, MDY` and `TimeZone=UTC` as startup parameters. Startup parameters
override the server, database and role settings, win over the `options` parameter and are what
`RESET` returns to, so no `SET` after connecting can give the configured values back. A SQL
client must run the user's SQL as the server is configured: on a day-first server
`'05/03/2024'` is 5 March, not 3 May.

## The change

Only `src/connection/establish.rs`. Every other file is byte-identical to the published
crate (this note is the one added file).

```diff
-        let mut params = vec![
-            // Sets the display format for date and time values,
-            // as well as the rules for interpreting ambiguous date input values.
-            ("DateStyle", "ISO, MDY"),
+        // DBased patch: `DateStyle` and `TimeZone` are not sent, so the server, database and
+        // role settings apply. See DBASED-PATCH.md.
+        let mut params = vec![
             // Sets the client-side encoding (character set).
             // <https://www.postgresql.org/docs/devel/multibyte.html#MULTIBYTE-CHARSET-SUPPORTED>
             ("client_encoding", "UTF8"),
-            // Sets the time zone for displaying and interpreting time stamps.
-            ("TimeZone", "UTC"),
         ];
```

DBased decodes dates and times as text, so nothing depends on the forced values. sqlx's binary
and `chrono`/`time` decoding is not used. The Core's own pool sets `DateStyle = 'ISO'` for the
text it reads back as input.

## Upgrading sqlx

1. Copy the new `sqlx-postgres` from the cargo registry over this directory.
2. Redo the change above, or drop the directory and the `[patch.crates-io]` entry if sqlx
   gained an option to leave the parameters out.
3. Run `cargo test -p dbased-core --features integration --test postgres_server_settings`.

A version of `sqlx-postgres` that does not match the patch makes cargo ignore it with the
warning "patch ... was not used in the crate graph"; that test then fails.
