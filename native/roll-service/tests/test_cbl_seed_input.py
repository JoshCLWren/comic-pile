import pytest
from roll_service.models import CblSeedInput

def test_batman_beyond_entry_7807():
    # Verify the specific entry for issue #7807
    entry = CblSeedInput.get_by_index(7807)
    assert entry.title == "Batman Beyond"
    assert entry.issue == 1
    assert entry.start_year == 2015
    assert entry.end_year == 2015
    assert entry.id1 == 82383
    assert entry.id2 == 490834