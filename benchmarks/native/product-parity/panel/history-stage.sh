input click 311 129 3
capture history-menu
input click 372 260
capture history-versions
input click 789 225
capture history-current
input click 507 289
capture history-compare-with
input click 502 345
capture history-saved
input click 615 213
capture history-back
input click 895 225
capture history-confirm
test "$(tail -1 "$file")" = "Current revision"
input click 810 250
sleep .5
test "$(tail -1 "$file")" = "Second revision"
capture history-restored
input click 917 211
sleep .5
test "$(tail -1 "$file")" = "Current revision"
capture history-undone
