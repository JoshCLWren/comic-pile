"""Guardrails for the selection-animations planning spec (issue #8119)."""

from pathlib import Path
import re


SPEC = Path("docs/SELECTION_ANIMATIONS_SPEC.md")


def test_selection_animations_spec_exists() -> None:
    """The v1 selection-animations spec document exists."""
    assert SPEC.exists(), "docs/SELECTION_ANIMATIONS_SPEC.md must exist"


def test_selection_animations_spec_covers_required_decisions() -> None:
    """The spec resolves the animation, unlock, preference, and verification contracts."""
    text = SPEC.read_text(encoding="utf-8")

    # v1 animation set named
    for animation in ("`die`", "`wheel`", "`longbox`", "`deck`", "`grid`"):
        assert animation in text, f"missing animation {animation}"

    # pool-size-to-animation selection rule including die-matching case
    assert "Pool-size-to-animation selection rule" in text
    assert "Supported die sizes are the fixed set **{2, 4, 6, 8, 10, 12, 20}**" in text
    assert "Pool size matches a supported die size" in text

    # unlock/progression and preference/rotation with no unresolved TBDs
    assert "Unlock and progression rules" in text
    assert "User preference and rotation behavior" in text
    assert "no unresolved product tbds" in text.lower()
    # no placeholder TBD markers
    assert not re.search(r"\bTBD\b", text.replace("TBDs", "")), "spec must not leave TBD placeholders"

    # contract stated for each animation
    assert "Pre-decided-result contract (all animations)" in text
    assert "Accessibility and motion contract (all animations)" in text
    assert "Viewport and verification contract" in text
    for heading in (
        "### `die` (signature)",
        "### `wheel` (prize wheel)",
        "### `longbox` (longbox flip)",
        "### `deck` (shuffled deck)",
        "### `grid` (grid highlight)",
    ):
        assert heading in text, f"missing per-animation section {heading}"
        section = text.split(heading, 1)[1].split("\n### ", 1)[0]
        assert "Pre-decided mapping:" in section
        assert "Motion-reduced:" in section
        assert "390px/1440px acceptance:" in section
        assert "Timing/feel (target):" in section
