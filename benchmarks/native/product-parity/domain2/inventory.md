# Domain2 register inventory

The initial filter ran against the register at the start of the lane. Each numeric ID has the prefix `BE-DOM-`.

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

| Area | P1 at start | P2 at start | P3 at start | Closed by this lane |
| --- | --- | --- | --- | --- |
| Act ledger and receipts | — | 041, 042 | 047, 050 | 042, 047 |
| Archives | — | — | 063 | — |
| Automations | — | — | 136 | 136 |
| Connected Folder appearance store | — | 013 | 019, 032 | — |
| Connected Folder identity | — | 006, 007, 008 | 028 | 006, 007, 008 |
| Connected Folder registry | — | 005, 009, 012 | 017, 026 | 005 |
| Connected Folder watch | — | — | 023 | — |
| Exclusive rename | — | 044 | — | — |
| Extended attributes | — | — | 061 | — |
| File operations | 034, 035 | 043, 046 | 049, 056, 060, 062 | 034, 035 |
| File visibility | — | — | 030 | — |
| History capture | — | 066, 067 | — | 067 |
| History checkpoints | — | 068 | — | — |
| History restore | — | 069 | 084, 085 | — |
| History turn undo | — | — | 086 | — |
| Ignore rules | — | 016 | 022 | — |
| Jobs | — | — | 138 | — |
| Managed Connected Folder deletion | — | 010 | — | — |
| Nesting | — | — | 024, 025, 027 | — |
| Path policy | — | — | 029 | — |
| Recall | — | — | 102 | — |
| Recall (AmpleFile Agent) | — | 077 | — | — |
| Recall (Worker) | — | 078 | 093 | — |
| Recently Deleted | — | 039, 040 | 048, 051, 052, 053, 054 | 039, 040, 048, 051, 052, 053, 054 |
| Requests | 104 | 112, 113 | 127, 128 | 104, 112, 113 |
| Role | — | 014, 015 | 020, 021, 031 | 014, 015 |
| Search | — | 070 | 087, 088, 090, 091 | 070 |
| Search (Chats) | — | — | 092 | — |
| Search (Standard Folder) | — | 071, 072, 073 | 089 | 071, 072, 073 |
| Settled deletion | — | — | 055 | — |
| Smart Search Chats | — | — | 096 | — |
| Smart Search OCR | — | 081 | 095 | — |
| Smart Search chunking | — | — | 098 | — |
| Smart Search content policy | — | 082, 083 | — | 082, 083 |
| Smart Search embedder | — | 075 | — | — |
| Smart Search extraction | — | 079, 080 | 097 | — |
| Smart Search indexing | — | 074 | 099 | — |
| Smart Search preferences | — | — | 101 | — |
| Smart Search ranking | — | — | 094 | — |
| Smart Search scheduling | — | 076 | — | — |
| Smart Search window | — | — | 100 | — |
| System Trash | — | — | 057, 058, 059 | — |

All 68 IDs outside the Closed column remain open. The partial and blocked lists are empty.
