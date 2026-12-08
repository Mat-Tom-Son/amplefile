#!/usr/bin/env bash
# Four optional live requests, in two matched pairs. Uses the same initial Chat each time.
set -euo pipefail
runner=$(realpath "$1")
active=$(realpath "$2")
baseline=$(realpath "$3")
bin=$(realpath "$4")
out=$(realpath -m "$5")
[[ ! -e $out && -f $active/fixture.json && -f $baseline/fixture.json ]]
[[ $active != "$baseline" && $active != "$baseline"/* && $baseline != "$active"/* ]]
mkdir -m 700 "$out"
launcher=$(dirname "$(realpath "$0")")/live-codex.sh
for spec in 01-release-silver 02-native-silver 03-native-copper 04-release-copper; do
    mode=${spec#*-}
    word=${mode##*-}
    variant=${mode%-*}
    mv -T "$active" "$active-previous-$spec"
    cp -a --reflink=auto "$baseline" "$active"
    cmp "$baseline/fixture.json" "$active/fixture.json"
    "$launcher" "$runner" "$variant" "$bin" "$active" "$out" "$spec" "$word" > "$out/$spec.log" 2>&1
    echo "Collected $spec"
done
python3 - "$out" <<'PY'
import json,sys,pathlib
out=pathlib.Path(sys.argv[1])
runs=[json.loads(p.read_text()) for p in sorted(out.glob('0*.json'))]
assert len(runs)==4 and len({r['codexSha256'] for r in runs})==1
assert all(r['model']=='gpt-6.2-sol' and r['sample']['exactReadback'] for r in runs)
pairs=[]
for word in ['Silver.','Copper.']:
    pair={r['variant']:r['sample']['returnToFirstVisibleMs'] for r in runs if r['sample']['reply']==word}
    pairs.append({'reply':word,**pair,'nativeMinusReleaseMs':pair['native']-pair['release']})
(out/'summary.json').write_text(json.dumps({'model':'gpt-6.2-sol','controlled':False,'matchedPromptPairs':pairs,'samples':runs},indent=2)+'\n')
PY
