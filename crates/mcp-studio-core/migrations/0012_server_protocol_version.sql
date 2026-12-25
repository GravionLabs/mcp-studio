-- The protocol version a server is connected with. NULL: automatic (the newest, with the fallback to
-- the handshake).
ALTER TABLE servers ADD COLUMN protocol_version TEXT;
