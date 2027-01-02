ALTER TABLE accounts ADD COLUMN is_admin BOOLEAN NOT NULL DEFAULT 0 CHECK (is_admin IN (0, 1));
UPDATE accounts SET is_admin = 1 WHERE name = 'admin';
