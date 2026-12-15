"""Redaction, so a credential cannot leave this package through a log line.

Two patterns, and nothing clever: a bearer token after the word "Bearer", and the value of any
known secret-shaped parameter. The filter is installed on this package's logger, which is where
every message in the prototype comes from, and it rewrites the record before any handler sees
it — including ``caplog``, which is how the test proves it.
"""

from __future__ import annotations

import logging
import re

LOGGER_NAME = "campus_usc_remote"

_BEARER = re.compile(r"(?i)\b(bearer)\s+[^\s,;\"']+")
# `code_challenge` must not match: the alternation is wrapped in word boundaries and an
# underscore is a word character, so `\bcode\b` cannot end before it.
_PARAMETER = re.compile(
    r"(?i)\b(access_token|refresh_token|id_token|client_secret|code_verifier|code|token|state)"
    r"\b(\s*[=:]\s*|\s+)([^\s&,;\"'}\]]+)"
)


def redact(text: str) -> str:
    """Return ``text`` with the value of anything credential-shaped replaced."""

    redacted = _BEARER.sub(lambda match: f"{match.group(1)} [redactado]", text)
    return _PARAMETER.sub(lambda match: f"{match.group(1)}{match.group(2)}[redactado]", redacted)


class SensitiveDataFilter(logging.Filter):
    """Rewrite the message of every record that passes through this logger."""

    def filter(self, record: logging.LogRecord) -> bool:  # noqa: A003 - logging's name
        try:
            message = record.getMessage()
        except Exception:  # a broken format string must not silence the record
            return True
        record.msg = redact(message)
        record.args = ()
        return True


def install(logger: logging.Logger | None = None) -> logging.Logger:
    """Attach the filter once; returns the logger for convenience."""

    target = logger or logging.getLogger(LOGGER_NAME)
    if not any(isinstance(item, SensitiveDataFilter) for item in target.filters):
        target.addFilter(SensitiveDataFilter())
    return target
