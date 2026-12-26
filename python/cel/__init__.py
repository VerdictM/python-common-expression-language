from importlib import import_module as _import_module
from types import ModuleType as _ModuleType

from . import stdlib
from .cel import *


def __getattr__(name: str) -> _ModuleType:
    if name == "cli":
        return _import_module(".cli", __name__)
    raise AttributeError(f"module {__name__!r} has no attribute {name!r}")
