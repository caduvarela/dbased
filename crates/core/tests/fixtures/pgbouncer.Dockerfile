# Postgres with PgBouncer in front of it. `CLIENT_TLS` is PgBouncer's `client_tls_sslmode`;
# the database itself has TLS off, which must not matter to a client.
FROM postgres:17
RUN apt-get update && apt-get install -y --no-install-recommends pgbouncer openssl \
    && rm -rf /var/lib/apt/lists/*
RUN openssl req -new -x509 -days 3650 -nodes -subj /CN=pooler \
        -keyout /etc/pgbouncer/tls.key -out /etc/pgbouncer/tls.crt \
    && chown postgres /etc/pgbouncer/tls.key /etc/pgbouncer/tls.crt
RUN printf '%s\n' '#!/bin/sh' 'set -e' \
    'cat > /etc/pgbouncer/pgbouncer.ini <<END' \
    '[databases]' \
    '* = host=127.0.0.1 port=5432 user=postgres password=$POSTGRES_PASSWORD' \
    '[pgbouncer]' \
    'listen_addr = 0.0.0.0' \
    'listen_port = 6432' \
    'auth_type = plain' \
    'auth_file = /etc/pgbouncer/users.txt' \
    'client_tls_sslmode = ${CLIENT_TLS:-disable}' \
    'client_tls_key_file = /etc/pgbouncer/tls.key' \
    'client_tls_cert_file = /etc/pgbouncer/tls.crt' \
    'client_tls_ca_file = /etc/pgbouncer/tls.crt' \
    'pool_mode = ${POOL_MODE:-session}' \
    'default_pool_size = ${POOL_SIZE:-20}' \
    'ignore_startup_parameters = ${IGNORE_PARAMETERS:-}' \
    'END' \
    'echo "\"postgres\" \"$POSTGRES_PASSWORD\"" > /etc/pgbouncer/users.txt' \
    'chown postgres /etc/pgbouncer/*' \
    'docker-entrypoint.sh postgres &' \
    'until pg_isready -q -h 127.0.0.1; do sleep 0.2; done' \
    'exec gosu postgres pgbouncer /etc/pgbouncer/pgbouncer.ini' > /pooled.sh && chmod +x /pooled.sh
CMD ["/pooled.sh"]
