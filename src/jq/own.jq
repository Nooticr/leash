# The functions of jq that are written in jq.
def map(f): [.[] | f];
def select(f): if f then . else empty end;
def recurse: recurse(.[]?);
def recurse(f; cond): recurse(f | select(cond));
def values: select(. != null);
def nulls: select(. == null);
def booleans: select(type == "boolean");
def numbers: select(type == "number");
def strings: select(type == "string");
def arrays: select(type == "array");
def objects: select(type == "object");
def iterables: select(type | . == "array" or . == "object");
def scalars: select(type | . != "array" and . != "object");
def finites: numbers;
def normals: select(type == "number" and . != 0);
def add(f): reduce f as $x (null; . + $x);
def add: add(.[]);
def range($n): range(0; $n; 1);
def range($from; $to): range($from; $to; 1);
def in($xs): . as $x | $xs | has($x);
def inside($xs): . as $x | $xs | contains($x);
def map_values(f): .[] |= f;
def with_entries(f): to_entries | map(f) | from_entries;
def del(f): delpaths([path(f)]);
def paths: path(..) | select(length > 0);
def paths(f): path(.. | select(f)) | select(length > 0);
def leaf_paths: paths(scalars);
def pick(f): . as $top | reduce path(f) as $p (null; setpath($p; $top | getpath($p)));
def any: any(.[]; .);
def all: all(.[]; .);
def any(f): any(.[]; f);
def all(f): all(.[]; f);
def first: .[0];
def last: .[-1];
def nth($n): .[$n];
def sort: _by(.; "sort");
def group_by(f): _by(map([f]); "group");
def sort_by(f): _by(map([f]); "sort");
def unique_by(f): [_by(map([f]); "group")[] | .[0]];
def unique: unique_by(.);
def min_by(f): _by(map([f]); "min");
def max_by(f): _by(map([f]); "max");
def min: _by(.; "min");
def max: _by(.; "max");
def index($s): indices($s) | .[0];
def rindex($s): indices($s) | .[-1:][0];
def flatten: flatten(1000000000);
def combinations:
  if length == 0 then [] else .[0][] as $x | (.[1:] | combinations) as $w | [$x] + $w end;
def combinations($n): . as $dot | [range($n)] | map($dot) | combinations;
def walk(f): def w: if type == "object" then map_values(w) elif type == "array" then map(w) else . end | f; w;
def transpose: [range(0; map(length) | max // 0) as $i | [.[][$i]]];
def tostream: path(def r: (.[]?|r), .; r) as $p | getpath($p)
  | reduce path(.[]?) as $q ([$p, .]; [$p + $q]);
def fromstream(f): { x: null, e: false } as $init
  | foreach f as $i ($init;
      if .e then $init else . end
      | if $i | length == 2
        then setpath(["e"]; $i[0] | length == 0) | setpath(["x"] + $i[0]; $i[1])
        else setpath(["e"]; $i[0] | length == 1) end;
      if .e then .x else empty end);
def truncate_stream(stream): . as $n | null | stream | . as $input
  | if (.[0] | length) > $n then setpath([0]; .[0][$n:]) else empty end;
def test($re; $flags): _match($re; $flags; true);
def test($re): test($re; null);
def match($re; $flags): _match($re; $flags; false) | .[];
def match($re): match($re; null);
def capture($re; $flags): match($re; $flags) | [.captures[] | select(.name != null) | { key: .name, value: .string }] | from_entries;
def capture($re): capture($re; null);
def scan($re; $flags): match($re; "g" + $flags) | if (.captures | length) > 0 then [.captures[].string] else .string end;
def scan($re): scan($re; null);
def splits($re; $flags): split($re; $flags) | .[];
def splits($re): splits($re; null);
def sub($re; with; $flags): . as $in | _edits($re; $flags) as [$edits, $rest]
  | reduce $edits[] as [$before, $names] ([];
      [$names | with | $before + .] as $new
      | reduce range($new | length) as $i (.; .[$i] += [$new[$i]]))
  | if . == [] then $in else .[] | join("") + $rest end;
def sub($re; with): sub($re; with; "");
def gsub($re; with): sub($re; with; "g");
def gsub($re; with; $flags): sub($re; with; $flags + "g");
def ascii_downcase: _case(false);
def ascii_upcase: _case(true);
def todateiso8601: strftime("%Y-%m-%dT%H:%M:%SZ");
def fromdateiso8601: strptime("%Y-%m-%dT%H:%M:%SZ") | mktime;
def todate: todateiso8601;
def fromdate: fromdateiso8601;
def date: todate;
def IN(s): any(s == .; .);
def IN(src; s): any(src == s; .);
def INDEX(stream; f): reduce stream as $row ({}; .[$row | f | tostring] |= $row);
def INDEX(f): INDEX(.[]; f);
def abs: if . < 0 then -. else . end;
def toarray: if type == "array" then . else [.] end;
def have_literal_numbers: true;
def have_decnum: true;
def isnan: false;
def isinfinite: false;
def isnormal: . != 0;
def trimstr($x): ltrimstr($x) | rtrimstr($x);
