"""Redaction, so a credential cannot leave this package through a log line.

Two things learned the hard way, both now under test:

* a filter attached to ``logging.getLogger("campus_usc_remote")`` does **not** see records
  emitted by ``campus_usc_remote.app`` — Python applies filters on the emitting logger and on
  handlers, never on the ancestors a record propagates through. So the redaction is installed as
  a log-record *factory*: every record in the process is rewritten when it is created, whoever
  emits it and whenever a handler is added later;
* a secret is not always ``token=value``. It also arrives as ``"access_token": "..."``, as a
  ``Cookie:`` header, as ``x-usc-moodle-session=`` or as a bare ``ars_…`` that a format string
  dropped into the message. All of those are covered below.
"""

from __future__ import annotations

import contextlib
import logging
import re

LOGGER_NAME = "campus_usc_remote"

_BEARER = re.compile(r"(?i)\b(bearer)\s+[^\s,;\"'}]+")
# The prefixes this prototype mints: recognising them catches a token interpolated as a value
# without a key, which is exactly how a log line leaks in practice.
_TOKEN_PREFIX = re.compile(r"\b(?:ars_|rt_|cd_|fam_)[A-Za-z0-9_-]{8,}")
# A ticket is a signed envelope with **no prefix of its own**: `base64url(claims + hmac)`, which
# always begins with `eyJ` because the claims are a JSON object. Recognising the shape is what
# catches a ticket interpolated as a bare value, the same reason the minted-token prefixes above
# exist. Nothing in a log line that starts with `eyJ` and runs long is a diagnostic.
_ENVELOPE = re.compile(r"\beyJ[A-Za-z0-9_=-]{16,}")
_NAMES = (
    "access_token",
    "refresh_token",
    "id_token",
    "client_secret",
    "code_verifier",
    "code",
    "cookie",
    "set-cookie",
    "sesskey",
    "token",
    "state",
    "x-usc-moodle-session",
    "x-usc-moodle-token",
    # The confirmation ticket is a capability this package mints: whoever holds it, plus an
    # approval, executes a write. It is not a bearer token and carries no recognisable prefix,
    # which is exactly why the bare-name rule has to list it — the SDK's own debug line prints
    # the whole `tools/call` arguments, so an unnamed ticket stayed in the log.
    "confirmation_token",
    "preview_id",
    "ticket",
)
# `code_challenge` cannot match: an underscore is a word character, so `\bcode\b` does not end
# before it, and public material stays readable in a log.
_PARAMETER = re.compile(
    r"(?i)([\"']?\b(?:" + "|".join(_NAMES) + r")\b[\"']?\s*[=:]\s*)([\"']?)([^\s&,;\"'}\]]+)(\2)"
)


def redact(text: str) -> str:
    """Return ``text`` with the value of anything credential-shaped replaced."""

    # Parameters first: a bare-token pass would leave the key pointing at a label and then the
    # parameter pass would redact that label again, doubling the brackets.
    redacted = _PARAMETER.sub(
        lambda match: f"{match.group(1)}{match.group(2)}[redactado]{match.group(4)}",
        text,
    )
    redacted = _BEARER.sub(lambda match: f"{match.group(1)} [redactado]", redacted)
    redacted = _TOKEN_PREFIX.sub("[redactado]", redacted)
    return _ENVELOPE.sub("[redactado]", redacted)


def _apply(record: logging.LogRecord) -> None:
    if isinstance(record.msg, str):
        record.msg = redact(record.msg)
    arguments = record.args
    if isinstance(arguments, dict):
        record.args = {
            key: redact(value) if isinstance(value, str) else value
            for key, value in arguments.items()
        }
    elif isinstance(arguments, tuple) and arguments:
        record.args = tuple(
            redact(value) if isinstance(value, str) else value for value in arguments
        )


class SensitiveDataFilter(logging.Filter):
    """Rewrite a record on its way through a handler."""

    def filter(self, record: logging.LogRecord) -> bool:  # noqa: A003 - logging's name
        try:
            _apply(record)
        except Exception:  # a broken record must not silence a log line
            return True
        return True


_installed = False


def install(logger: logging.Logger | None = None) -> logging.Logger:
    """Install the global record factory once, plus a handler filter for belt and braces."""

    global _installed
    if not _installed:
        previous = logging.getLogRecordFactory()

        def factory(*args, **kwargs):  # noqa: ANN001, ANN002, ANN003 - logging's own shape
            record = previous(*args, **kwargs)
            # never break logging because of redaction
            with contextlib.suppress(Exception):
                _apply(record)
            return record

        logging.setLogRecordFactory(factory)
        _installed = True

    target = logger or logging.getLogger(LOGGER_NAME)
    if not any(isinstance(item, SensitiveDataFilter) for item in target.filters):
        target.addFilter(SensitiveDataFilter())
    return target
