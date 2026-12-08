#[tokio::test]
async fn schema_drift_check_detects_dropped_column() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a column first
    client
        .batch_execute("ALTER TABLE public.threads ADD COLUMN drift_probe_column text;")
        .await
        .unwrap();

    // Now drop the column
    client
        .batch_execute("ALTER TABLE public.threads DROP COLUMN drift_probe_column;")
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_column_with_default() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a column with a default value
    client
        .batch_execute("ALTER TABLE public.threads ADD COLUMN drift_probe_column text DEFAULT 'default_value';")
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_foreign_key_constraint() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Create a table for the foreign key
    client
        .batch_execute(
            "CREATE TABLE public.some_table (id integer PRIMARY KEY);",
        )
        .await
        .unwrap();

    // Add a foreign key constraint
    client
        .batch_execute(
            "ALTER TABLE public.threads ADD CONSTRAINT ck_threads_fk FOREIGN KEY (some_id) REFERENCES public.some_table(id);",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_dropped_foreign_key_constraint() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Create a table for the foreign key
    client
        .batch_execute(
            "CREATE TABLE public.some_table (id integer PRIMARY KEY);",
        )
        .await
        .unwrap();

    // Add a foreign key constraint
    client
        .batch_execute(
            "ALTER TABLE public.threads ADD CONSTRAINT ck_threads_fk FOREIGN KEY (some_id) REFERENCES public.some_table(id);",
        )
        .await
        .unwrap();

    // Drop the foreign key constraint
    client
        .batch_execute("ALTER TABLE public.threads DROP CONSTRAINT ck_threads_fk;")
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_primary_key_addition() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a primary key constraint
    client
        .batch_execute(
            "ALTER TABLE public.threads ADD CONSTRAINT ck_threads_pk PRIMARY KEY (id);",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_primary_key_dropping() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a primary key constraint
    client
        .batch_execute(
            "ALTER TABLE public.threads ADD CONSTRAINT ck_threads_pk PRIMARY KEY (id);",
        )
        .await
        .unwrap();

    // Drop the primary key constraint
    client
        .batch_execute("ALTER TABLE public.threads DROP CONSTRAINT ck_threads_pk;")
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_unique_constraint_addition() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a unique constraint
    client
        .batch_execute(
            "ALTER TABLE public.threads ADD CONSTRAINT ck_threads_unique UNIQUE (some_column);",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_unique_constraint_dropping() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a unique constraint
    client
        .batch_execute(
            "ALTER TABLE public.threads ADD CONSTRAINT ck_threads_unique UNIQUE (some_column);",
        )
        .await
        .unwrap();

    // Drop the unique constraint
    client
        .batch_execute("ALTER TABLE public.threads DROP CONSTRAINT ck_threads_unique;")
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_check_constraint_addition() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a CHECK constraint
    client
        .batch_execute(
            "ALTER TABLE public.threads ADD CONSTRAINT ck_threads_check CHECK (char_length(title) > 0);",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_check_constraint_dropping() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a CHECK constraint
    client
        .batch_execute(
            "ALTER TABLE public.threads ADD CONSTRAINT ck_threads_check CHECK (char_length(title) > 0);",
        )
        .await
        .unwrap();

    // Drop the CHECK constraint
    client
        .batch_execute("ALTER TABLE public.threads DROP CONSTRAINT ck_threads_check;")
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_new_table_addition() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a new table
    client
        .batch_execute(
            "CREATE TABLE public.new_table (id integer PRIMARY KEY, name text);",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_new_table_dropping() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a new table
    client
        .batch_execute(
            "CREATE TABLE public.new_table (id integer PRIMARY KEY, name text);",
        )
        .await
        .unwrap();

    // Drop the new table
    client
        .batch_execute("DROP TABLE public.new_table;")
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_sequence_addition() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a sequence
    client
        .batch_execute(
            "CREATE SEQUENCE public.new_sequence START 1 INCREMENT 1;",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_column_default_addition() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a default value to a column
    client
        .batch_execute(
            "ALTER TABLE public.threads ALTER COLUMN drift_probe_column SET DEFAULT 'default_value';",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_trigger_addition() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a trigger
    client
        .batch_execute(
            "CREATE TRIGGER trg_threads_insert ON public.threads FOR INSERT EXECUTE FUNCTION public.handle_thread_insert();",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_partition_addition() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a partition
    client
        .batch_execute(
            "CREATE TABLE public.threads_partition (LIKE public.threads INCLUDING ALL);",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_view_addition() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a view
    client
        .batch_execute(
            "CREATE VIEW public.threads_view AS SELECT id, title FROM public.threads;",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_column_type_change() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Change column type from text to varchar
    client
        .batch_execute(
            "ALTER TABLE public.threads ALTER COLUMN drift_probe_column TYPE varchar;",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_column_nullability_change() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Make a column NOT NULL
    client
        .batch_execute(
            "ALTER TABLE public.threads ALTER COLUMN drift_probe_column SET NOT NULL;",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_column_default_change() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Change column default
    client
        .batch_execute(
            "ALTER TABLE public.threads ALTER COLUMN drift_probe_column SET DEFAULT '';",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}