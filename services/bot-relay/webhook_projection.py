"""Bounded scalar selection from an already authenticated generic webhook."""
import math
import re

MAX_FILTERS = 8
MAX_CONTEXT = 12
MAX_PATH = 160
MAX_DEPTH = 10
MAX_STRING = 512
MAX_SAFE_NUMBER = 2**53 - 1
_MISSING = object()
_INDEX = re.compile(r"0|[1-9][0-9]{0,9}", re.ASCII)


def fits_utf8(value, limit):
    try:
        return len(value.encode("utf-8")) <= limit
    except UnicodeError:
        return False


def valid_pointer(value):
    return (isinstance(value, str) and value.startswith("/")
            and value.count("/") <= MAX_DEPTH and fits_utf8(value, MAX_PATH)
            and not any(ord(char) < 32 or 127 <= ord(char) <= 159 for char in value)
            and not re.search(r"~(?![01])", value))


def scalar_kind(value):
    if value is None:
        return "null"
    if isinstance(value, str) and fits_utf8(value, MAX_STRING):
        return "string"
    if type(value) is bool:
        return "boolean"
    if type(value) in (int, float) and abs(value) <= MAX_SAFE_NUMBER and math.isfinite(value):
        return "number"
    return None


def valid_filter(rule):
    if (not isinstance(rule, dict) or not rule.keys() <= {"path", "op", "value"}
            or not valid_pointer(rule.get("path"))):
        return False
    op, value = rule.get("op"), rule.get("value")
    if op == "exists":
        return value is None
    if op not in ("equals", "notEquals") or not isinstance(value, dict):
        return False
    kind = value.get("kind")
    if kind == "null":
        return set(value) == {"kind"}
    return (kind in ("string", "boolean", "number") and set(value) == {"kind", "value"}
            and kind == scalar_kind(value.get("value")))


def valid_configuration(config):
    if not isinstance(config, dict) or set(config) != {"filters", "contextPaths"}:
        return False
    filters, paths = config["filters"], config["contextPaths"]
    return (isinstance(filters, list) and isinstance(paths, list) and bool(filters or paths)
            and len(filters) <= MAX_FILTERS and len(paths) <= MAX_CONTEXT
            and all(valid_filter(rule) for rule in filters)
            and all(valid_pointer(path) for path in paths) and len(set(paths)) == len(paths))


def lookup(payload, path):
    value = payload
    for part in path[1:].split("/"):
        part = part.replace("~1", "/").replace("~0", "~")
        if isinstance(value, dict):
            value = value.get(part, _MISSING)
        elif isinstance(value, list) and _INDEX.fullmatch(part) and int(part) < len(value):
            value = value[int(part)]
        else:
            return _MISSING
    return value


def matches(payload, rule):
    actual = lookup(payload, rule["path"])
    if rule["op"] == "exists":
        return actual is not _MISSING
    kind = scalar_kind(actual)
    if kind is None:
        return False
    expected = rule["value"]
    equal = kind == expected["kind"] and actual == expected.get("value")
    return equal if rule["op"] == "equals" else not equal


def project(payload, config):
    """None rejects this delivery. An empty dict matches but reveals no fields."""
    if not all(matches(payload, rule) for rule in config["filters"]):
        return None
    result = {}
    for path in config["contextPaths"]:
        value = lookup(payload, path)
        if scalar_kind(value) is not None:
            result[path] = value
    return result
