use rusqlite::Connection;

// The upgrade fixtures seed data with today's store before reconstructing an older schema.
pub fn remove_v14(conn: &Connection) {
    conn.execute_batch(
        "DROP TRIGGER messages_ai;
         DROP TRIGGER messages_ad;
         DROP TRIGGER messages_au;
         DROP INDEX vault_messages;
         DROP TABLE vault_keys;
         ALTER TABLE messages DROP COLUMN vault_record;
         ALTER TABLE messages DROP COLUMN vault_origin_msg;
         ALTER TABLE messages DROP COLUMN vault_origin_thread;
         ALTER TABLE messages DROP COLUMN vault_trades;
         ALTER TABLE mms_parts DROP COLUMN vault_record;
         ALTER TABLE mms_parts DROP COLUMN vault_thumb;",
    )
    .unwrap();
    let (_, triggers) = sms_store::schema::SCHEMA_V1
        .split_once("CREATE TRIGGER messages_ai")
        .unwrap();
    conn.execute_batch(&format!("CREATE TRIGGER messages_ai{triggers}"))
        .unwrap();
}
