ALTER TABLE event_ingestion_queue
    ADD COLUMN lease_token UUID;
