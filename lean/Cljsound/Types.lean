import Cljsound.Syntax

namespace Cljsound

inductive Ty where
  | never
  | nil
  | bool
  | int64
  | str
  | kw
  | kwLit (name : String)
  | hmapNil
  | hmapCons (key : String) (value rest : Ty)
  | union (left right : Ty)
  deriving Repr, BEq, DecidableEq

def Ty.consume (t : Ty) (budget : Nat) : Option Nat :=
  match budget with
  | 0 => none
  | n + 1 => match t with
    | .hmapCons _ left right | .union left right =>
      (left.consume n).bind right.consume
    | _ => some n
termination_by structural t

def join (left right : Ty) : Ty :=
  if left = .never then right
  else if right = .never ∨ left = right then left
  else .union left right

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

def intCoverage : Ty → Coverage
  | .never => .empty
  | .int64 => .all
  | .union l r => (intCoverage l).combine (intCoverage r)
  | _ => .none

def mayString : Ty → Bool
  | .str => true
  | .union l r => mayString l || mayString r
  | _ => false

def mayIndexString (map key : Ty) : Bool :=
  mayString map && match intCoverage key with
  | .all | .mixed => true
  | _ => false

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
  | .union l r => join (lookupTy key fallback l) (lookupTy key fallback r)
  | _ => fallback

def anyKeyTy (fallback : Ty) : Ty → Ty
  | .never => .never
  | .hmapCons _ v rest => join v (anyKeyTy fallback rest)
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
  | .union l r => join (refineLookup key onlyNil l) (refineLookup key onlyNil r)
  | .hmapCons k value rest =>
    if key == k then
      let value := keepNil onlyNil value
      if value = .never then .never else .hmapCons k value rest
    else
      let rest := refineLookup key onlyNil rest
      if rest = .never then .never else .hmapCons k value rest
  | ty => if onlyNil then ty else .never

end Cljsound
