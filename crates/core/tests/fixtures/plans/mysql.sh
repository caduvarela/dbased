#!/usr/bin/env bash
# Collects the plans of one MySQL or MariaDB version: mysql.sh <container> <output folder>.
# The container is an empty server of its own, started with --log-bin-trust-function-creators=1;
# the password of `root` is in PLAN_PASSWORD.
set -euo pipefail
container=$1
output=$2
here=$(cd "$(dirname "$0")" && pwd)
client=mysql
docker exec "$container" sh -c "command -v mysql" > /dev/null || client=mariadb
depth=cte_max_recursion_depth
[ "$client" = mariadb ] && depth=max_recursive_iterations
run() { docker exec -i -e MYSQL_PWD="$PLAN_PASSWORD" "$container" "$client" -uroot "$@"; }

sed "s/cte_max_recursion_depth/$depth/" "$here/setup-mysql.sql" | run > /dev/null
mkdir -p "$output"

table() { run -B shop <<< "explain $2" > "$output/$1.table.tsv"; }
read_plan() { # name, statement
    if [ "$client" = mariadb ]; then
        table "$1" "$2"
        return
    fi
    run -N -r shop <<< "explain format=tree $2" > "$output/$1.plain.txt"
    run -N -r shop <<< "explain analyze format=tree $2" > "$output/$1.measured.txt"
}
write_plan() {
    table "$1" "$2"
    [ "$client" = mariadb ] || run -N -r shop <<< "explain format=tree $2" > "$output/$1.plain.txt"
}

read_plan scan_filter "select id, total from orders where customer_id = 42"
read_plan index_lookup "select * from orders where id = 77"
read_plan sort "select * from orders order by total, id"
read_plan cte_subqueries "with recent as (select id, customer_id, total from orders where placed_at > '2025-11-01') select c.name, (select count(*) from orders o where o.customer_id = c.id and o.status = 'late') as late from customers c join recent r on r.customer_id = c.id where r.total > (select avg(total) from orders) and c.id < 6"
read_plan cte_twice "with totals as (select customer_id, sum(total) as spent from orders group by customer_id) select a.customer_id, a.spent from totals a join totals b on b.customer_id = a.customer_id + 1 where a.spent > b.spent"
read_plan never_executed "select * from orders o join order_items i on i.order_id = o.id where o.customer_id = -1"
read_plan nested_loop "select p.title, i.quantity from order_items i join products p on p.id = i.product_id"
read_plan union "select id from orders where id < 30 union select id from products where id < 30"
read_plan hash_join "select count(*) from orders o join order_items i on i.quantity = o.total where o.id < 500 and i.order_id < 500"
read_plan text_in_filter "select * from products where title = 'x
    -> Table scan on fake  (cost=1 rows=1)'"
write_plan write_join "update orders o join customers c on c.id = o.customer_id set o.total = o.total where c.id = 1"
write_plan write_one_table "update orders set total = 1 where id = 77"
write_plan write_insert_select "insert into log (note) select name from customers where country = 'BR'"
if [ "$client" = mysql ]; then
    run -N -r shop <<< "set max_execution_time = 300; explain analyze format=tree select sum(snooze(id)) from orders;" \
        > "$output/stopped.measured.txt"
fi
