//! What the catalog says about an object (docs/PROJECT.md 19.4). Names arrive quoted by the
//! server, and everything that is SQL was printed by it.

use sqlx::postgres::types::Oid;

pub(super) mod access;
pub(super) mod objects;
pub(super) mod relation;
pub(super) mod routine;
pub(super) mod standalone;

#[derive(Debug, Default, Clone)]
pub(super) struct Table {
    pub name: String,
    pub unlogged: bool,
    pub partition_key: Option<String>,
    pub partition_of: Option<PartitionOf>,
    /// The tables it inherits from, in their order.
    pub parents: Vec<String>,
    /// As the catalog keeps them, `name=value`; those of the TOAST table start with `toast.`.
    pub options: Vec<String>,
    pub tablespace: Option<String>,
    /// Only when it is not `heap`.
    pub access_method: Option<String>,
    pub replica_identity: ReplicaIdentity,
    pub row_security: bool,
    pub forced_row_security: bool,
    pub comment: Option<String>,
    /// Its own or inherited `CHECK` constraints.
    pub has_checks: bool,
    /// Sequences owned by a column that are not those of identity columns.
    pub sequences: Vec<Sequence>,
    pub columns: Vec<Column>,
    pub constraints: Vec<Constraint>,
    pub indexes: Vec<Index>,
    pub statistics: Vec<Statistics>,
    pub rules: Vec<Rule>,
    pub triggers: Vec<Trigger>,
    pub policies: Vec<Policy>,
    pub access: Vec<Access>,
}

#[derive(Debug, Clone)]
pub(super) struct PartitionOf {
    pub parent: String,
    /// `FOR VALUES ...` or `DEFAULT`.
    pub bound: String,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReplicaIdentity {
    /// The primary key, or the index marked as such.
    #[default]
    Default,
    Nothing,
    Full,
}

#[derive(Debug, Default, Clone)]
pub(super) struct View {
    pub name: String,
    pub materialized: bool,
    pub options: Vec<String>,
    pub tablespace: Option<String>,
    pub access_method: Option<String>,
    /// The query, as the server prints it.
    pub definition: String,
    pub comment: Option<String>,
    pub columns: Vec<Column>,
    pub indexes: Vec<Index>,
    pub statistics: Vec<Statistics>,
    pub rules: Vec<Rule>,
    pub triggers: Vec<Trigger>,
    pub access: Vec<Access>,
}

#[derive(Debug, Default, Clone)]
pub(super) struct Column {
    pub name: String,
    pub type_name: String,
    /// Written in `CREATE TABLE`; else it comes from a parent and only its changes are.
    pub local: bool,
    pub collation: Option<String>,
    pub compression: Option<&'static str>,
    pub default: Option<String>,
    pub generated: Option<String>,
    /// Computed on read; else the generated value is stored.
    pub virtual_generated: bool,
    pub identity: Option<Identity>,
    pub not_null: bool,
    /// Only where `NOT NULL` is a constraint of its own.
    pub not_null_constraint: Option<NotNull>,
    /// What the parents give an inherited column.
    pub parent_default: Option<String>,
    pub parent_not_null: bool,
    /// Only when it is not that of the type.
    pub storage: Option<&'static str>,
    pub statistics: Option<i32>,
    pub options: Vec<String>,
    pub comment: Option<String>,
}

#[derive(Debug, Default, Clone)]
pub(super) struct NotNull {
    pub name: String,
    /// The one the server would give it, so that it need not be written.
    pub usual_name: bool,
    pub no_inherit: bool,
    pub validated: bool,
    /// Declared on this table, or on a partition; else it only comes from a parent.
    pub local: bool,
    pub comment: Option<String>,
}

#[derive(Debug, Clone)]
pub(super) struct Identity {
    pub always: bool,
    pub sequence: Sequence,
}

#[derive(Debug, Default, Clone)]
pub(super) struct Sequence {
    pub oid: Oid,
    pub name: String,
    /// The column that owns it.
    pub column: String,
    pub type_name: String,
    pub start: i64,
    pub increment: i64,
    pub minimum: i64,
    pub maximum: i64,
    pub cache: i64,
    pub cycle: bool,
    pub unlogged: bool,
    pub comment: Option<String>,
}

#[derive(Debug, Default, Clone)]
pub(super) struct Constraint {
    pub name: String,
    pub definition: String,
    pub validated: bool,
    /// A foreign key to this table through a unique index that is not a constraint, so it
    /// can only be added once the index exists.
    pub needs_index: bool,
    pub comment: Option<String>,
}

#[derive(Debug, Default, Clone)]
pub(super) struct Index {
    /// With its schema.
    pub name: String,
    pub short_name: String,
    /// `None` for an index that a constraint creates.
    pub definition: Option<String>,
    /// Only for an index that a constraint creates; else they are in the definition.
    pub options: Vec<String>,
    pub tablespace: Option<String>,
    /// Column number and statistics target of expression columns.
    pub statistics: Vec<(i32, i32)>,
    pub clustered: bool,
    pub replica_identity: bool,
    pub comment: Option<String>,
}

#[derive(Debug, Default, Clone)]
pub(super) struct Statistics {
    pub name: String,
    pub definition: String,
    pub target: Option<i32>,
    pub owner: String,
    pub comment: Option<String>,
}

#[derive(Debug, Default, Clone)]
pub(super) struct Rule {
    pub name: String,
    pub definition: String,
    /// `O`, `D`, `R` or `A`, as `pg_trigger.tgenabled`.
    pub enabled: char,
    pub comment: Option<String>,
}

#[derive(Debug, Default, Clone)]
pub(super) struct Trigger {
    pub name: String,
    /// `None` for a clone of a trigger of the partitioned table.
    pub definition: Option<String>,
    pub enabled: char,
    /// The state of the trigger it was cloned from.
    pub parent_enabled: Option<char>,
    pub comment: Option<String>,
}

#[derive(Debug, Default, Clone)]
pub(super) struct Policy {
    pub name: String,
    pub permissive: bool,
    /// `pg_policy.polcmd`.
    pub command: char,
    pub roles: Vec<String>,
    pub using: Option<String>,
    pub check: Option<String>,
    pub comment: Option<String>,
}

/// Owner and privileges of one object.
#[derive(Debug, Default, Clone)]
pub(super) struct Access {
    /// `TABLE`, `VIEW`, `MATERIALIZED VIEW`, `SEQUENCE`, `FUNCTION` or `PROCEDURE`.
    pub kind: &'static str,
    pub name: String,
    /// `None`: the owner follows that of the table.
    pub owner: Option<String>,
    pub privileges: Vec<Privilege>,
}

/// One difference from the privileges a new object has.
#[derive(Debug, Default, Clone)]
pub(super) struct Privilege {
    /// `false` revokes a default one.
    pub granted: bool,
    pub column: Option<String>,
    pub grantee: String,
    pub privilege: String,
    pub grantable: bool,
}

#[derive(Debug, Default, Clone)]
pub(super) struct Routine {
    pub procedure: bool,
    /// Schema, name and argument types.
    pub signature: String,
    pub definition: String,
    pub comment: Option<String>,
    pub access: Access,
}

/// A sequence asked for on its own.
#[derive(Debug, Clone)]
pub(super) struct StandaloneSequence {
    pub sequence: Sequence,
    pub owner: Option<Owner>,
    pub last_value: LastValue,
    pub access: Vec<Access>,
}

/// The column a sequence belongs to.
#[derive(Debug, Clone)]
pub(super) struct Owner {
    pub identity: bool,
    pub table: String,
    pub column: String,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum LastValue {
    Value(i64),
    Unused,
    /// This user may not read it.
    Hidden,
}

#[derive(Debug, Default, Clone)]
pub(super) struct Role {
    pub name: String,
    pub superuser: bool,
    pub inherit: bool,
    pub create_role: bool,
    pub create_database: bool,
    pub login: bool,
    pub replication: bool,
    pub bypass_row_security: bool,
    /// Negative: none.
    pub connection_limit: i32,
    pub valid_until: Option<String>,
    pub comment: Option<String>,
    /// How many settings are kept with it, whose values are never read.
    pub settings: u64,
    pub memberships: Vec<Membership>,
}

#[derive(Debug, Clone)]
pub(super) struct Membership {
    pub role: String,
    pub admin: bool,
    /// Only since Postgres 16.
    pub inherit: Option<bool>,
    pub set: Option<bool>,
}
