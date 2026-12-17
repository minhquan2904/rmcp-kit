# Restart a service

## When to use

The health check of a service fails for more than 5 minutes.

## Steps

1. Check the logs for the last error.
2. Restart the service: `systemctl restart my-service`.
3. Confirm `GET /healthz` returns `ok`.

## Rollback

If the service does not come back, redeploy the previous version.
