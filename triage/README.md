# Feedback triage

Run on a schedule (cron or a systemd timer on the server):

    DATABASE_URL_FILE=/run/secrets/feedback_db triage | triage/export.sh seattlecyclist/mandate_of_earth

Each pass groups pending reports, labels them, replays bugs that carry a match log, and marks
every report `triaged` so the reporting agent gets a `feedback.updated` event. Only two kinds of
group become public issues: a bug that the replayer reproduced, or an idea, balance or rules
report that three different players sent. Issue text is scrubbed of emails, links, IP addresses,
key-like strings and mentions, and never includes player ids, match ids or log pointers.
Raw reports stay in the private database for 12 months.

Until the engine's replayer lands, `NoReplay` is used, so bug reports stay private.
