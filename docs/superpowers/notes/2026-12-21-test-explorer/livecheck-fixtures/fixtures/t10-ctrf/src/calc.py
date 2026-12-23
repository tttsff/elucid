def add(a: int, b: int) -> int:
    """Return a + b."""
    return a + b

def reject_bad_input(value: int) -> int:
    if value <= 0:
        raise ValueError("bad input")
    return value
def skipped_feature() -> None:
    """Fixture placeholder for the skipped test location."""
    return None
