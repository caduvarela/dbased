#!/usr/bin/env bash
# Collects the plans of one PostgreSQL version: postgres.sh <container> <output folder>.
# The container is an empty server of its own, with the user `postgres`.
set -euo pipefail
container=$1
output=$2
here=$(cd "$(dirname "$0")" && pwd)
run() { docker exec -i "$container" psql -qXAtU postgres; }

run < "$here/setup-postgres.sql"
mkdir -p "$output"

collect() { # name, statement, settings
    local plain="format json, verbose, settings"
    local measured="analyze, buffers, verbose, settings, format json"
    run <<< "${3:-} begin; explain ($plain) $2; rollback;" > "$output/$1.plain.json"
    run <<< "${3:-} begin; explain ($measured) $2; rollback;" > "$output/$1.measured.json"
}

alone="set max_parallel_workers_per_gather = 0;"
collect scan_filter "select id, total from orders where customer_id = 42"
collect index_lookup "select * from orders where id = 77"
collect sort_to_disk "select * from orders order by total, id" "set work_mem = '64kB'; $alone"
collect hash_to_disk "select o.id, c.name from orders o join customers c on c.id = o.customer_id" \
    "set work_mem = '64kB'; set enable_mergejoin = off; $alone"
collect parallel "select status, count(*), sum(total) from orders group by status" \
    "set min_parallel_table_scan_size = 0; set parallel_setup_cost = 0; set parallel_tuple_cost = 0;"
collect cte_subplans "with recent as materialized (select id, customer_id, total from orders where placed_at > '2025-11-01') select c.name, (select count(*) from orders o where o.customer_id = c.id and o.status = 'late') as late from customers c join recent r on r.customer_id = c.id where r.total > (select avg(total) from orders) and c.id < 60" \
    "set jit = off; $alone"
collect never_executed "select * from orders o join order_items i on i.order_id = o.id where o.id = -1"
collect nested_loop "select c.name, o.total from customers c join orders o on o.customer_id = c.id where c.id < 40" \
    "set enable_hashjoin = off; set enable_mergejoin = off; set enable_material = off; set enable_memoize = off; $alone"
collect computed_condition "select o.id from orders o join order_items i on i.order_id = o.id where o.total % 7 = 0 and o.total::text like '%9%'" "$alone"
collect wrong_estimate "select count(*) from orders o join order_items i on i.order_id = o.id where o.customer_id % 10 = 0 and o.customer_id % 5 = 0" "$alone"
collect partitions "select count(*) from parts where created >= '2025-06-01' and created < '2025-07-01'"
collect write_trigger "update orders set total = total + 1 where id between 10 and 60"
collect jit "select count(*) from products where price > 5 and title like 'product 1%'" \
    "set jit = on; set jit_above_cost = 0; set jit_inline_above_cost = 0; set jit_optimize_above_cost = 0; $alone"
