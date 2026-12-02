import Cljsound.Api
namespace generated

def checkModule (exprs : List Cljsound.CoreExpr) :
    List (Cljsound.Verdict × List Cljsound.Finding) :=
  Cljsound.checkModule exprs

def hoverAt (findings : List Cljsound.Finding) (cursor : UInt64) :
    Option Cljsound.Finding :=
  Cljsound.hoverAt findings cursor

end generated
