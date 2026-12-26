import Cljsound.Syntax

namespace Cljsound

inductive Val where
  | nil
  | bool (value : Bool)
  | int64 (value : Int64)
  | str (value : String)
  | kw (name : String)
  | hmap (entries : List (String × Val))
  | vector (entries : List Val)
  | seq (entries : List Val)
  deriving Repr

inductive Failure where
  | typeError (code : String)
  | runtimeError (code : String)
  | outOfFuel
  | unknown (reason : String)
  deriving Repr, DecidableEq

abbrev Outcome := Except Failure Val
abbrev VEnv := List Val

def Val.isNil : Val → Bool
  | .nil => true
  | _ => false

def Val.truthy : Val → Bool
  | .nil => false
  | .bool b => b
  | _ => true

def getValue (map key fallback : Val) : Val :=
  match map, key with
  | .hmap entries, .kw k => (entries.lookup k).getD fallback
  | _, _ => fallback

def getOutcome (map key fallback : Val) : Outcome :=
  match map, key with
  | .str _, .int64 _ => .error (.unknown "indexed-string-get")
  | .vector _, .int64 _ => .error (.unknown "indexed-vector-get")
  | _, _ => .ok (getValue map key fallback)

def incValue : Val → Outcome
  | .int64 n =>
    if n == 9223372036854775807 then .error (.runtimeError "long-overflow")
    else .ok (.int64 (n + 1))
  | _ => .error (.typeError "inc")

def insertEntry (key : String) (value rest : Val) : Outcome :=
  match rest with
  | .hmap entries =>
    if (entries.lookup key).isSome then .error (.runtimeError "duplicate-key")
    else .ok (.hmap ((key, value) :: entries))
  | _ => .error (.unknown "invalid-map-ast")

def consVector (value rest : Val) : Outcome :=
  match rest with
  | .vector entries => .ok (.vector (value :: entries))
  | _ => .error (.unknown "invalid-vector-ast")

def Predicate.apply (pred : Predicate) (v : Val) : Bool :=
  match pred with
  | .boolean => match v with | .bool _ => true | _ => false
  | .integer => match v with | .int64 _ => true | _ => false
  | .string => match v with | .str _ => true | _ => false
  | .keyword => match v with | .kw _ => true | _ => false
  | .vector => match v with | .vector _ => true | _ => false
  | .map => match v with | .hmap _ => true | _ => false
  | .seq => match v with | .seq _ => true | _ => false
  | .coll => match v with | .hmap _ | .vector _ | .seq _ => true | _ => false
  | .sequential => match v with | .vector _ | .seq _ => true | _ => false
  | .trueQ => match v with | .bool true => true | _ => false
  | .falseQ => match v with | .bool false => true | _ => false
  | .truthy => v.truthy

def collectionValue (op : CollectionOp) (value : Val) : Outcome :=
  let onItems (items : List Val) : Val :=
    match op with
    | .last => items.reverse.headD .nil
    | .vec => .vector items
    | .seq => if items.isEmpty then .nil else .seq items
    | .test p => .bool (p.apply value)
    | .containsKey _ => .bool false
    | .first => items.headD .nil
    | .rest => .seq items.tail
    | .next => if items.tail.isEmpty then .nil else .seq items.tail
    | .count => .int64 (Int64.ofNat items.length)
  match value with
  | .nil => .ok (onItems [])
  | .vector entries => .ok (onItems entries)
  | .seq entries =>
    match op with
    | .containsKey _ => .error (.unknown "collection-input")
    | _ => .ok (onItems entries)
  | .str s =>
    match op with
    | .test p => .ok (.bool (p.apply value))
    | .count => .ok (.int64 (Int64.ofNat (s.foldl
        (fun total c => total + if c.toNat < 65536 then 1 else 2) 0)))
    | _ => .error (.unknown "collection-input")
  | .hmap entries =>
    match op with
    | .test p => .ok (.bool (p.apply value))
    | .containsKey key => .ok (.bool (entries.lookup key).isSome)
    | .count => .ok (.int64 (Int64.ofNat entries.length))
    | _ => .error (.unknown "collection-input")
  | _ =>
    match op with
    | .test p => .ok (.bool (p.apply value))
    | _ => .error (.unknown "collection-input")

def checkedLong (n : Int) : Outcome :=
  if -9223372036854775808 ≤ n ∧ n ≤ 9223372036854775807
  then .ok (.int64 (Int64.ofInt n))
  else .error (.runtimeError "long-overflow")

def numericValue (op : NumericOp) (left right : Val) : Outcome :=
  match left, right with
  | .int64 a, .int64 b => match op with
    | .add => checkedLong (a.toInt + b.toInt)
    | .sub => checkedLong (a.toInt - b.toInt)
    | .mul => checkedLong (a.toInt * b.toInt)
    | .lt => .ok (.bool (a < b))
    | .le => .ok (.bool (a ≤ b))
    | .gt => .ok (.bool (a > b))
    | .ge => .ok (.bool (a ≥ b))
    | .eq => .ok (.bool (a == b))
  | _, _ => .error (.typeError op.name)

def Val.isNumericIdentity : Val → Bool
  | .nil | .int64 _ => true
  | _ => false

def numericIdentityValue (multiply : Bool) (value : Val) : Outcome :=
  if value.isNumericIdentity then .ok value else .error (.typeError (if multiply then "*" else "+"))

def conjValue (coll item : Val) : Outcome :=
  match coll with
  | .nil => .ok (.seq [item])
  | .vector entries => .ok (.vector (entries ++ [item]))
  | .seq entries => .ok (.seq (item :: entries))
  | _ => .error (.unknown "conj-input")

def assocEntries (key : String) (value : Val) : List (String × Val) → List (String × Val)
  | [] => [(key, value)]
  | (k, v) :: rest =>
    if key == k then (k, value) :: rest
    else (k, v) :: assocEntries key value rest

def assocValue (map key value : Val) : Outcome :=
  match map, key with
  | .nil, .kw k => .ok (.hmap [(k, value)])
  | .hmap entries, .kw k => .ok (.hmap (assocEntries k value entries))
  | _, _ => .error (.unknown "assoc-input")

def destructMapValue : Val → Outcome
  | .seq _ => .error (.unknown "seq-map-destructuring")
  | v => .ok v

def run (env : VEnv) : CoreExpr → Outcome
  | .at _ e => run env e
  | .unchecked reason => .error (.unknown reason)
  | .assumeInputs .. => .error (.unknown "definition")
  | .checkArg _ _ arg => run env arg
  | .contractCall _ | .assumeCall .. => .error (.unknown "contract-call")
  | .destructMap arg => (run env arg).bind destructMapValue
  | .wrongArity op _ => .error (.typeError op)
  | .nil => .ok .nil
  | .bool b => .ok (.bool b)
  | .int64 v => .ok (.int64 v)
  | .str v => .ok (.str v)
  | .kw name => .ok (.kw name)
  | .var i =>
    match env[i]? with
    | some v => .ok v
    | none => .error (.unknown "unbound-variable")
  | .emptyMap => .ok (.hmap [])
  | .entry key value rest => (run env value).bind fun v =>
    (run env rest).bind (insertEntry key v)
  | .emptyVector => .ok (.vector [])
  | .vectorCons value rest => (run env value).bind fun v =>
    (run env rest).bind (consVector v)
  | .collection op arg => (run env arg).bind (collectionValue op)
  | .numeric op left right => (run env left).bind fun a =>
    (run env right).bind (numericValue op a)
  | .numericIdentity multiply arg => (run env arg).bind (numericIdentityValue multiply)
  | .conj coll item => (run env coll).bind fun c => (run env item).bind (conjValue c)
  | .assoc map key value => (run env map).bind fun m =>
    (run env key).bind fun k => (run env value).bind (assocValue m k)
  | .letE _ value body => (run env value).bind fun v => run (v :: env) body
  | .seq first rest => (run env first).bind fun _ => run env rest
  | .ifE test yes no => (run env test).bind fun v =>
    if v.truthy then run env yes else run env no
  | .someQ arg => (run env arg).bind fun v => .ok (.bool (!v.isNil))
  | .notE arg => (run env arg).bind fun v => .ok (.bool (!v.truthy))
  | .andE left right => (run env left).bind fun v =>
    if v.truthy then run env right else .ok v
  | .orE left right => (run env left).bind fun v =>
    if v.truthy then .ok v else run env right
  | .inc arg => (run env arg).bind incValue
  | .get map key fallback => (run env map).bind fun m =>
    (run env key).bind fun k => (run env fallback).bind (getOutcome m k)

def CoreExpr.cost : CoreExpr → Nat
  | .at _ e | .someQ e | .notE e | .inc e | .collection _ e | .numericIdentity _ e
  | .destructMap e | .checkArg _ _ e =>
    e.cost + 1
  | .entry _ l r | .vectorCons l r | .numeric _ l r | .conj l r | .seq l r | .letE _ l r
  | .andE l r | .orE l r =>
    max l.cost r.cost + 1
  | .get a b c | .ifE a b c | .assoc a b c => max a.cost (max b.cost c.cost) + 1
  | _ => 1

def eval (fuel : Nat) (env : VEnv) (expr : CoreExpr) : Outcome :=
  if expr.cost ≤ fuel then run env expr else .error .outOfFuel

end Cljsound
