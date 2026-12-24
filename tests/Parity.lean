import Cljsound.Api

open Cljsound

private def tag : Verdict → String
  | .accepted .int64 => "accepted:Int64"
  | .accepted .nil => "accepted:Nil"
  | .definiteTypeError code (some .int64) (some .nil) => s!"definite:{code}:Nil"
  | .definiteTypeError code (some .str) (some .nil) => s!"definite:{code}:String<-Nil"
  | .accepted _ => "accepted"
  | .definiteTypeError code (some (.hmapOpt ..)) _ => s!"definite-map:{code}"
  | .possibleTypeError code (some (.hmapCons ..)) _ _ | .possibleTypeError code (some (.hmapOpt ..)) _ _ => s!"possible-map:{code}"
  | .possibleTypeError code (some .int64) (some (.union .int64 .str)) (some .int64) =>
    s!"possible:{code}:Int64|String"
  | .unchecked why => s!"unchecked:{why}"
  | _ => "unexpected"

private def optionalN : Ty := .hmapOpt "n" .int64 .hmapOpen

def main : IO Unit := do
  let exprs := [.at ⟨0, 12⟩ (.inc (.at ⟨5, 6⟩ (.int64 7))), .inc .nil,
    .inc (.ifE (.bool false) (.int64 7) (.str "s")), .unchecked "external",
    .get (.entry "n" .nil .emptyMap) (.kw "n") (.int64 0),
    .collection .count (.conj (.vectorCons (.nil) .emptyVector) (.str "s")),
    .get (.assoc .nil (.kw "n") (.numeric .add (.int64 4) (.int64 2))) (.kw "n") .nil,
    .assumeInputs [some .int64] (.at ⟨20, 27⟩ (.inc (.var 0))),
    .assumeInputs [some (.hmapCons "n" .int64 .hmapOpen), none]
      (.at ⟨30, 42⟩ (.inc (.get (.destructMap (.var 0)) (.kw "n") .nil))),
    .assumeCall false ⟨50, 60⟩ (.at ⟨52, 58⟩ (.checkArg "f" .int64 .nil)) .int64
      (.at ⟨61, 68⟩ (.inc (.var 0))),
    .assumeCall true ⟨110, 120⟩ (.at ⟨112, 118⟩ (.inc .nil)) .nil
      (.at ⟨121, 128⟩ (.inc (.var 0))),
    .orE .nil (.int64 1), .andE (.int64 1) .nil,
    .assumeInputs [some (.union .nil .int64)]
      (.orE (.notE (.someQ (.var 0))) (.at ⟨70, 80⟩ (.inc (.var 0)))),
    .checkArg "g" (.hmapCons "a" .int64 .hmapOpen)
      (.entry "a" (.int64 1) (.entry "a" (.str "s") .emptyMap)),
    .assumeInputs [some (.union .nil .str)]
      (.ifE (.someQ (.var 0)) (.bool false) (.at ⟨90, 99⟩ (.checkArg "f" .str (.var 0)))),
    .assumeInputs [some (.union .nil .str)]
      (.orE (.var 0) (.at ⟨100, 109⟩ (.checkArg "f" .str (.var 0)))),
    .checkArg "h" optionalN (.entry "n" (.str "s") .emptyMap),
    .checkArg "h" optionalN (.entry "n" (.int64 1) .emptyMap),
    .checkArg "h" optionalN .emptyMap,
    .assumeInputs [some optionalN]
      (.at ⟨130, 140⟩ (.inc (.get (.var 0) (.kw "n") (.int64 0))))]
  let checked := checkModule exprs
  for (verdict, _) in checked do IO.println (tag verdict)
  for cursor in [4, 5, 6, 12, 20, 30, 52, 61, 70, 90, 100, 110, 112, 121, 130] do
    match hoverAt (checked.flatMap Prod.snd) cursor with
    | some f => IO.println s!"{f.span.start}:{f.span.stop}:{tag f.verdict}:{f.contract}:{f.clantic}"
    | none => IO.println "not-found"
