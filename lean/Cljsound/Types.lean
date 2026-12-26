import Cljsound.Syntax

namespace Cljsound

def Ty.consume (t : Ty) (budget : Nat) : Option Nat :=
  match budget with
  | 0 => none
  | n + 1 => match t with
    | .hmapCons _ left right | .hmapOpt _ left right | .union left right =>
      (left.consume n).bind right.consume
    | .vector elem | .seq elem => elem.consume n
    | _ => some n
termination_by structural t

-- Equality walks shared types as trees, which is exponential in their depth.
-- Types over this budget stay an uncompared union. It is larger than the budget
-- of `limitVerdict`, so no type small enough to report is affected.
def joinBudget : Nat := 8192

def join (left right : Ty) : Ty :=
  if left = .never then right
  else if right = .never then left
  else if (left.consume joinBudget).isSome ∧ left = right then left
  else .union left right

theorem join_self {t : Ty} (h : (t.consume joinBudget).isSome) : join t t = t := by
  simp [join, h]

inductive Coverage where
  | empty
  | all
  | none
  | mixed
  deriving Repr, DecidableEq

def Coverage.combine : Coverage → Coverage → Coverage
  | .empty, b => b
  | a, .empty => a
  | .all, .all => .all
  | .none, .none => .none
  | _, _ => .mixed

def Coverage.orElse : Coverage → Coverage → Coverage
  | .all, _ | _, .all => .all
  | .empty, b => b
  | a, .empty => a
  | .none, .none => .none
  | _, _ => .mixed

def intCoverage : Ty → Coverage
  | .never => .empty
  | .int64 => .all
  | .union l r => (intCoverage l).combine (intCoverage r)
  | _ => .none

def numericIdentityCoverage : Ty → Coverage
  | .never => .empty
  | .nil | .int64 => .all
  | .union l r => (numericIdentityCoverage l).combine (numericIdentityCoverage r)
  | _ => .none

def Coverage.product : Coverage → Coverage → Coverage
  | .empty, _ | _, .empty => .empty
  | .none, _ | _, .none => .none
  | .all, .all => .all
  | _, _ => .mixed

def NumericOp.resultTy : NumericOp → Ty
  | .add | .sub | .mul => .int64
  | _ => .bool

def conjTy (item : Ty) : Ty → Option Ty
  | .never => some .never
  | .union l r => do
    let a ← conjTy item l
    let b ← conjTy item r
    return join a b
  | .nil => some (.seq item)
  | .vector elem => some (.vector (join item elem))
  | .seq elem => some (.seq (join item elem))
  | _ => none

def assocTy (key : String) (value : Ty) : Ty → Option Ty
  | .never => some .never
  | .union l r => do
    let a ← assocTy key value l
    let b ← assocTy key value r
    return join a b
  | .nil | .hmapNil => some (.hmapCons key value .hmapNil)
  | .hmapCons k field rest =>
    if key == k then some (.hmapCons k value rest)
    else (assocTy key value rest).map (.hmapCons k field)
  | .hmapOpt k field rest =>
    if key == k then some (.hmapCons k value rest)
    else (assocTy key value rest).map (.hmapOpt k field)
  | _ => none

def mayString : Ty → Bool
  | .str => true
  | .union l r => mayString l || mayString r
  | _ => false

def mayIndexString (map key : Ty) : Bool :=
  mayString map && match intCoverage key with
  | .all | .mixed => true
  | _ => false

def mayVector : Ty → Bool
  | .vector _ => true
  | .union l r => mayVector l || mayVector r
  | _ => false

def mayIndexVector (map key : Ty) : Bool :=
  mayVector map && match intCoverage key with
  | .all | .mixed => true
  | _ => false

def maySeq : Ty → Bool
  | .seq _ => true
  | .union l r => maySeq l || maySeq r
  | _ => false

def lookupHitsOpen (key : String) : Ty → Bool
  | .hmapOpen => true
  | .hmapCons k _ rest | .hmapOpt k _ rest =>
    if key == k then false else lookupHitsOpen key rest
  | .union l r => lookupHitsOpen key l || lookupHitsOpen key r
  | _ => false

def mayHaveOpenMap : Ty → Bool
  | .hmapOpen => true
  | .hmapCons _ _ rest | .hmapOpt _ _ rest => mayHaveOpenMap rest
  | .union l r => mayHaveOpenMap l || mayHaveOpenMap r
  | _ => false

def mayLookupOpenMap (map key : Ty) : Bool :=
  match key with
  | .never => false
  | .kwLit k => lookupHitsOpen k map
  | .union l r => mayLookupOpenMap map l || mayLookupOpenMap map r
  | _ => mayHaveOpenMap map

def itemsTy (op : CollectionOp) (elem : Ty) : Ty :=
  match op with
  | .first | .last => join elem .nil
  | .vec => .vector elem
  | .test _ | .containsKey _ => .bool
  | .rest => .seq elem
  | .next | .seq => join (.seq elem) .nil
  | .count => .int64

def collectionTy (op : CollectionOp) : Ty → Option Ty
  | .never => some .never
  | .union l r => do
    let a ← collectionTy op l
    let b ← collectionTy op r
    return join a b
  | .nil => some (match op with
    | .first | .next | .last | .seq => .nil
    | .test _ | .containsKey _ => .bool
    | .vec => .vector .never
    | .rest => .seq .never
    | .count => .int64)
  | .vector elem => some (itemsTy op elem)
  | .seq elem =>
    match op with
    | .containsKey _ => none
    | _ => some (itemsTy op elem)
  | .hmapNil | .hmapOpen | .hmapCons .. | .hmapOpt .. =>
    match op with
    | .count => some .int64
    | .test _ | .containsKey _ => some .bool
    | _ => none
  | .str =>
    match op with | .count => some .int64 | .test _ => some .bool | _ => none
  | _ => match op with | .test _ => some .bool | _ => none

def keepNil (onlyNil : Bool) : Ty → Ty
  | .never => .never
  | .nil => if onlyNil then .nil else .never
  | .union l r => join (keepNil onlyNil l) (keepNil onlyNil r)
  | ty => if onlyNil then .never else ty

def keepFalsy : Ty → Ty
  | .bool => .bool
  | .nil => .nil
  | .union l r => join (keepFalsy l) (keepFalsy r)
  | _ => .never

def lookupTy (key : String) (fallback : Ty) : Ty → Ty
  | .never => .never
  | .hmapCons k v rest => if key == k then v else lookupTy key fallback rest
  | .hmapOpt k v rest => if key == k then join v fallback else lookupTy key fallback rest
  | .union l r => join (lookupTy key fallback l) (lookupTy key fallback r)
  | _ => fallback

def anyKeyTy (fallback : Ty) : Ty → Ty
  | .never => .never
  | .hmapCons _ v rest | .hmapOpt _ v rest => join v (anyKeyTy fallback rest)
  | .union l r => join (anyKeyTy fallback l) (anyKeyTy fallback r)
  | _ => fallback

def getTy (map fallback : Ty) : Ty → Ty
  | .never => .never
  | .kw => anyKeyTy fallback map
  | .kwLit key => lookupTy key fallback map
  | .union l r => join (getTy map fallback l) (getTy map fallback r)
  | _ => if map = .never then .never else fallback

def mapShape : Ty → Bool
  | .hmapNil => true
  | .hmapCons _ _ rest => mapShape rest
  | _ => false

-- The same transformed shape represents both an absent key and a present Nil
-- only when testing the result of the two-argument lookup.
def refineLookup (key : String) (onlyNil : Bool) : Ty → Ty
  | .never => .never
  | .hmapOpen => .hmapOpen
  | .union l r => join (refineLookup key onlyNil l) (refineLookup key onlyNil r)
  | .hmapCons k value rest =>
    if key == k then
      let value := keepNil onlyNil value
      if value = .never then .never else .hmapCons k value rest
    else
      let rest := refineLookup key onlyNil rest
      if rest = .never then .never else .hmapCons k value rest
  | .hmapOpt k value rest =>
    if key == k then
      let value := keepNil onlyNil value
      if onlyNil then .hmapOpt k value rest
      else if value = .never then .never else .hmapCons k value rest
    else
      let rest := refineLookup key onlyNil rest
      if rest = .never then .never else .hmapOpt k value rest
  | ty => if onlyNil then ty else .never

structure MapField where
  required : Bool
  ty : Ty
  deriving Repr, DecidableEq

def consField (key : String) (field : MapField) :
    Option (List (String × MapField) × Bool) → Option (List (String × MapField) × Bool)
  | some (fields, isOpen) =>
    if (fields.lookup key).isSome then none else some ((key, field) :: fields, isOpen)
  | none => none

def mapFields : Ty → Option (List (String × MapField) × Bool)
  | .hmapNil => some ([], false)
  | .hmapOpen => some ([], true)
  | .hmapCons k v rest => consField k ⟨true, v⟩ (mapFields rest)
  | .hmapOpt k v rest => consField k ⟨false, v⟩ (mapFields rest)
  | _ => none

def mapHeaded : Ty → Bool
  | .hmapNil | .hmapOpen | .hmapCons .. | .hmapOpt .. => true
  | _ => false

-- An optional field may be absent, so a disjoint value type is a definite
-- mismatch only when one side requires the key.
def fieldCoverage (sub : Ty → Ty → Coverage) (actual : List (String × MapField))
    (actualOpen : Bool) (acc : Coverage) (field : String × MapField) : Coverage :=
  match acc with
  | .none => .none
  | _ =>
    match actual.lookup field.1 with
    | some found =>
      let present := found.required || !field.2.required
      match sub found.ty field.2.ty with
      | .empty => if present then acc else .none
      | .all => if present then acc else .mixed
      | .none => if found.required || field.2.required then .none else .mixed
      | .mixed => .mixed
    | none =>
      if actualOpen then .mixed
      else if field.2.required then .none else acc

-- `mapFields` describes only closed or open spines with distinct keys; any other
-- pair of map types (a duplicate key or a union tail) is compared as `.mixed`.
def mapCoverage (sub : Ty → Ty → Coverage) (a e : Ty) : Coverage :=
  match mapFields a, mapFields e with
  | some (af, aOpen), some (ef, eOpen) =>
    let reqCheck := ef.foldl (fieldCoverage sub af aOpen) Coverage.all
    match reqCheck with
    | .none => .none
    | _ =>
      if eOpen then reqCheck
      else
        let extra := af.filter fun (k, _) => (ef.lookup k).isNone
        if extra.any fun (_, field) => field.required then .none
        else if aOpen || extra.any fun (_, field) => field.ty != .never then .mixed
        else reqCheck
  | _, _ => if mapHeaded a && mapHeaded e then .mixed else .none

def subtyCoverageFuel : Nat → Ty → Ty → Coverage
  | 0, _, _ => .mixed
  | _ + 1, .never, _ => .empty
  | _ + 1, _, .never => .none
  | fuel + 1, .union l r, expected =>
    (subtyCoverageFuel fuel l expected).combine (subtyCoverageFuel fuel r expected)
  | fuel + 1, actual, .union l r =>
    (subtyCoverageFuel fuel actual l).orElse (subtyCoverageFuel fuel actual r)
  | fuel + 1, actual, expected =>
    match actual, expected with
    | .nil, .nil => .all
    | .bool, .bool => .all
    | .int64, .int64 => .all
    | .str, .str => .all
    | .kw, .kw => .all
    | .kwLit _, .kw => .all
    | .kw, .kwLit _ => .mixed
    | .kwLit a, .kwLit b => if a == b then .all else .none
    | .vector a, .vector e =>
      match subtyCoverageFuel fuel a e with
      | .empty | .all => .all
      | _ => .mixed
    | .seq a, .seq e =>
      match subtyCoverageFuel fuel a e with
      | .empty | .all => .all
      | _ => .mixed
    | a, e => mapCoverage (subtyCoverageFuel fuel) a e

def subtyCoverage (actual expected : Ty) : Coverage :=
  subtyCoverageFuel 64 actual expected

end Cljsound
