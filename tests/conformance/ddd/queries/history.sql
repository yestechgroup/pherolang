-- Employment terms and pay rates that overlap a period, per worker
-- (DD10 conformance fixture, issue pherolang#505).
WITH worker_history AS (
    SELECT
        et.effective_from,
        et.effective_to,
        pr.hourly_rate
    FROM employment e
    JOIN employment_terms et ON et.employment_id = e.id
    JOIN pay_rate pr ON pr.employment_id = e.id
    WHERE e.worker_id = :workerId
)
SELECT effective_from, effective_to, hourly_rate
FROM worker_history
WHERE effective_from < :periodEnd
  AND (effective_to IS NULL OR effective_to > :periodStart)
ORDER BY effective_from;
