-- The `outputSchema` a tool declared when a flow run called it, so that a replay can check the
-- recorded result without the server.
ALTER TABLE flow_run_calls ADD COLUMN output_schema TEXT;
