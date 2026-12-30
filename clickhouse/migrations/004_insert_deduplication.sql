-- Enable a bounded deduplication log for non-replicated MergeTree inserts.
-- Each durable PostgreSQL ingestion batch uses its UUID as insert_deduplication_token.
ALTER TABLE events MODIFY SETTING non_replicated_deduplication_window = 10000;
