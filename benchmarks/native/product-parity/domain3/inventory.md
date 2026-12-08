# Domain3 register inventory

The filter ran on the lane's starting register at `4520f3f0`. Every numeric ID in the inventory has the prefix `BE-DOM-`. The register stays with the coordinator.

```python
import json
from itertools import groupby

rows = json.load(open("benchmarks/native/parity-register/register.json"))["findings"]
rows = sorted(
    (r for r in rows if r["status"] == "open" and r["slice"] == "BE-DOM"),
    key=lambda r: (r["area"], r["severity"], r["id"]),
)
for area, items in groupby(rows, key=lambda r: r["area"]):
    print(area, ", ".join(f'{r["id"]} ({r["severity"]})' for r in items))
```

| Area | P2 at Start | P3 at Start | Closed | Partial | Blocked | Open |
| --- | --- | --- | --- | --- | --- | --- |
| Act ledger and receipts | 041 | 050 | — | — | — | 041, 050 |
| Archives | — | 063 | — | — | — | 063 |
| Connected Folder appearance store | 013 | 019, 032 | 013, 019, 032 | — | — | — |
| Connected Folder identity | — | 028 | — | — | — | 028 |
| Connected Folder registry | 009, 012 | 017, 026 | 009, 017, 026 | 012 | — | — |
| Connected Folder watch | — | 023 | 023 | — | — | — |
| Exclusive rename | 044 | — | — | — | — | 044 |
| Extended attributes | — | 061 | — | — | — | 061 |
| File operations | 043, 046 | 049, 056, 060 | 043, 056 | — | — | 046, 049, 060 |
| File visibility | — | 030 | — | — | — | 030 |
| History capture | 066 | — | 066 | — | — | — |
| History checkpoints | 068 | — | — | — | — | 068 |
| History restore | 069 | 084, 085 | — | — | — | 069, 084, 085 |
| History turn undo | — | 086 | — | — | — | 086 |
| Ignore rules | 016 | 022 | — | — | — | 016, 022 |
| Jobs | — | 138 | — | — | — | 138 |
| Managed Connected Folder deletion | 010 | — | 010 | — | — | — |
| Nesting | — | 024, 025, 027 | 025 | — | — | 024, 027 |
| Path policy | — | 029 | — | — | — | 029 |
| Recall | — | 102 | — | — | — | 102 |
| Recall (AmpleFile Agent) | 077 | — | — | — | — | 077 |
| Recall (Worker) | 078 | 093 | 078 | — | — | 093 |
| Requests | — | 127, 128 | 127 | — | — | 128 |
| Role | — | 020, 021, 031 | 031 | — | — | 020, 021 |
| Search | — | 087, 088, 090, 091 | 087, 088, 091 | — | — | 090 |
| Search (Chats) | — | 092 | 092 | — | — | — |
| Search (Standard Folder) | — | 089 | — | — | — | 089 |
| Settled deletion | — | 055 | — | — | — | 055 |
| Smart Search Chats | — | 096 | 096 | — | — | — |
| Smart Search OCR | 081 | 095 | — | — | 081, 095 | — |
| Smart Search chunking | — | 098 | 098 | — | — | — |
| Smart Search embedder | 075 | — | 075 | — | — | — |
| Smart Search extraction | 079, 080 | 097 | 097 | — | 079, 080 | — |
| Smart Search indexing | 074 | 099 | 074 | — | — | 099 |
| Smart Search preferences | — | 101 | 101 | — | — | — |
| Smart Search ranking | — | 094 | — | 094 | — | — |
| Smart Search scheduling | 076 | — | 076 | — | — | — |
| Smart Search window | — | 100 | — | — | — | 100 |
| System Trash | — | 057, 058, 059 | — | — | — | 057, 058, 059 |

The starting list had no P1 findings and no open Automation entries. The contract audit is in the [lane report](README.md).
