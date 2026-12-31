//! The fixed English the Core puts in an error after its kind, listed once so that the UI can
//! say it in the user's language. One ending in a space is followed by a path or by what
//! the system said, which is shown as sent.

macro_rules! sentences {
    ($(($variant:ident, $key:literal, $english:literal),)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum CoreSentence {
            $($variant,)*
        }

        impl CoreSentence {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];

            pub fn english(self) -> &'static str {
                match self {
                    $(Self::$variant => $english,)*
                }
            }

            /// Where the UI keeps its text.
            pub fn text_key(self) -> &'static str {
                match self {
                    $(Self::$variant => concat!("core_sentence.", $key),)*
                }
            }
        }
    };
}

// @NOTE: a new sentence needs its text in every locale; a test of the UI checks that.
#[rustfmt::skip]
sentences![
    (AcquiringConnection, "acquiring_connection", "acquiring a pool connection"),
    (PreparingSession, "preparing_session", "preparing the session"),
    (OpeningCancelConnection, "opening_cancel_connection", "opening a cancel connection"),
    (SendingCancel, "sending_cancel", "sending the cancel"),
    (BrowseStopped, "browse_stopped", "the browse was stopped"),
    (AttemptCancelled, "attempt_cancelled", "the connection attempt was cancelled"),
    (NotOpen, "not_open", "the connection is not open"),
    (PoolClosed, "pool_closed", "the connection pool is closed"),
    (ReadOnlySetting, "read_only_setting", "this connection is read only (Edit connection > Environment > Read only)"),
    (ReadOnlyPooler, "read_only_pooler", "a connection pooler answers at this address and read only cannot be guaranteed through it; connect directly to the server, or turn Read only off and use a database user without write permission"),
    (SettingsChanged, "settings_changed", "the connection settings changed while connecting"),
    (ShuttingDown, "shutting_down", "the core is shutting down"),
    (ReceiverDropped, "receiver_dropped", "the result receiver was dropped"),
    (WorkerStopped, "worker_stopped", "the SQLite worker thread stopped"),
    (CannotOpen, "cannot_open", "cannot open "),
    (CannotCreate, "cannot_create", "could not create "),
    (ExportSeveral, "export_several", "an export runs exactly one statement"),
    (ExportNoRows, "export_no_rows", "the statement returns no rows"),
    (ExportTemporaryTable, "export_temporary_table", "the statement reads a temporary table, which only the tab's own session can see"),
    (ExcelColumns, "excel_columns", "Excel holds at most 16,384 columns"),
    (NoSqlToExport, "no_sql_to_export", "this driver has no SQL to export as"),
    (NoSqlToCopy, "no_sql_to_copy", "this driver has no SQL to copy as"),
    (NotCountable, "not_countable", "only one query that reads and changes nothing can be counted"),
    (TransactionFailed, "transaction_failed", "the tab's transaction has failed; roll it back first"),
    (ColumnNotEditable, "column_not_editable", "the column is not editable"),
    (RowNotLoaded, "row_not_loaded", "the row is not loaded"),
    (DefaultOnlyNewRow, "default_only_new_row", "only a new row can take the default"),
    (NoSuchCell, "no_such_cell", "no such cell"),
    (NullNothingToSave, "null_nothing_to_save", "NULL has nothing to save"),
    (NoColumnSelected, "no_column_selected", "no column is selected"),
    (ColumnOutOfRange, "column_out_of_range", "a column is out of range"),
    (InListOneColumn, "in_list_one_column", "an IN list takes one column"),
    (BadDelimiter, "bad_delimiter", "the delimiter must be one ASCII character other than a quote or a line break"),
    (NoFileName, "no_file_name", "the export path has no file name"),
    (BadSelection, "bad_selection", "the selection is not a valid range of the script"),
    (EmptyTableName, "empty_table_name", "the table name is empty"),
    (UnknownConnection, "unknown_connection", "unknown connection"),
    (UnknownFolder, "unknown_folder", "unknown folder"),
    (MoveTargetMissing, "move_target_missing", "what to move before is not there"),
    (NoSshSecretToSave, "no_ssh_secret_to_save", "a connection without SSH has no SSH secret to save"),
    (NoFilePassword, "no_file_password", "a database file has no password to save"),
    (NeedsName, "needs_name", "the connection needs a name"),
    (NeedsHost, "needs_host", "the connection needs a host"),
    (SessionSavingOff, "session_saving_off", "saving the session is turned off"),
    (PasswordNeedsEncryption, "password_needs_encryption", "the server takes this user's password only over an encrypted connection (caching_sha2_password). Set Encryption to Encrypted; if the server has no TLS, ask its administrator to turn it on, or for a user with mysql_native_password"),
    (CertificateUnreadable, "certificate_unreadable", "the certificate file cannot be read: "),
    (CertificateNotFile, "certificate_not_file", "the certificate path is not a file: "),
    (CertificateDamaged, "certificate_damaged", "the certificate file is damaged: "),
    (CertificateUnusable, "certificate_unusable", "the certificate file holds a certificate that cannot be used: "),
    (CertificateNone, "certificate_none", "the certificate file holds no certificate: "),
    (CreateExportFile, "create_export_file", "could not create the export file: "),
    (WriteExportFile, "write_export_file", "could not write the export file: "),
    (FinishExportFile, "finish_export_file", "could not finalize the export file: "),
    (ValueNotWritten, "value_not_written", "the value could not be written: "),
    (QueryNotWritten, "query_not_written", "the query file could not be written: "),
    (QueryNotRenamed, "query_not_renamed", "the query file could not be renamed: "),
    (QueryNameTaken, "query_name_taken", "a file with this name already exists: "),
    (ConfigEmpty, "config_empty", "the config file is empty; restore it, or delete it to start over"),
    (ConfigHeld, "config_held", "another instance is holding the config file"),
    (ConfigLockOpen, "config_lock_open", "cannot open the config lock: "),
    (ConfigLock, "config_lock", "cannot lock the config file: "),
    (ConfigRead, "config_read", "cannot read config: "),
    (ConfigWrite, "config_write", "cannot write config: "),
    (ConfigDirectory, "config_directory", "cannot create config directory: "),
    (ConfigInvalid, "config_invalid", "invalid config file: "),
    (ConnectionsInvalid, "connections_invalid", "invalid [[connections]]: "),
    (NoConfigDirectory, "no_config_directory", "no config directory: "),
    (NoCacheDirectory, "no_cache_directory", "no cache directory: "),
    (NoHomeDirectory, "no_home_directory", "no home directory: "),
    (NotUtf8Path, "not_utf8_path", "the path is not valid UTF-8"),
    (NotUtf8Certificate, "not_utf8_certificate", "the certificate path is not valid UTF-8"),
    (NotUtf8Key, "not_utf8_key", "the key path is not valid UTF-8"),
    (SeveralStatements, "several_statements", "only one statement can run at a time; nothing was run"),
    (NulByte, "nul_byte", "the statement contains a NUL byte; nothing was run"),
    (SessionClosedByCaller, "session_closed_by_caller", "(it was closed)"),
    (SessionDrainTimeout, "session_drain_timeout", "(the cancel was not answered in time)"),
    (SessionCheckFailed, "session_check_failed", "(the server did not answer the check after a cancel)"),
    (SessionConnectionError, "session_connection_error", "(the connection failed)"),
    (SessionInterrupted, "session_interrupted", "(it was interrupted in the middle of an operation)"),
];

impl CoreSentence {
    /// The sentence `detail` is, or starts with, and what follows it.
    pub fn find(detail: &str) -> Option<(Self, &str)> {
        let matching = Self::ALL.iter().filter_map(|sentence| {
            let rest = detail.strip_prefix(sentence.english())?;
            let goes_on = sentence.english().ends_with(' ');
            (goes_on || rest.is_empty()).then_some((*sentence, rest))
        });
        // @NOTE: "could not create " begins longer sentences too, so the longest one wins.
        matching.max_by_key(|(sentence, _)| sentence.english().len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sentence_is_found_whole_or_with_what_follows_it() {
        let whole = CoreSentence::find("preparing the session");
        assert_eq!(whole, Some((CoreSentence::PreparingSession, "")));

        let followed = CoreSentence::find("cannot read config: denied");
        assert_eq!(followed, Some((CoreSentence::ConfigRead, "denied")));

        assert_eq!(CoreSentence::find("preparing the session twice"), None);
        assert_eq!(CoreSentence::find("something else"), None);
    }

    #[test]
    fn every_sentence_is_found_by_its_own_words() {
        for sentence in CoreSentence::ALL {
            let found = CoreSentence::find(sentence.english());
            assert_eq!(found, Some((*sentence, "")), "{sentence:?}");
        }
    }
}
