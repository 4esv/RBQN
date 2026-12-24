# Multicore bench (#104, #110): five workloads a BQN user would write.
# Usage: <bqn> bench/wow/multicore.bqn sum|fma|max|add|scan
# Prints the result, then "t=<seconds>" spent on the operation alone (inputs excluded).
n ← 1e8
Rep ← { •Show 𝕨 ⋄ •Out "t=" ∾ •Repr (•MonoTime@) - 𝕩 }
# NOTE: 𝔽 returns an array. Picking an element makes rbqn compute a lazy result inside the
# timing; the checksum of every element is taken after it.
_arr ← { t ← •MonoTime@ ⋄ r ← 𝔽 𝕩 ⋄ ¯1⊑r ⋄ d ← (•MonoTime@) - t ⋄ •Show 1000003|+´r ⋄ •Out "t=" ∾ •Repr d }
w ← ⊑•args
{ w≡"sum" ?                                  # +´ over 1e8 i32
  a ← n ⥊ 100000‿2‿3
  t ← •MonoTime@ ⋄ (+´ a) Rep t
; w≡"fma" ?                                  # (a×b)+c over 1e8 f64; ⌈´ forces and checks it
  a ← n ⥊ 0.5‿1.5‿2.25 ⋄ b ← n ⥊ 3.5‿0.25 ⋄ c ← n ⥊ 1.125‿7.5‿2‿0.75
  t ← •MonoTime@ ⋄ (⌈´ (a×b)+c) Rep t
; w≡"max" ?                                  # ⌈´ over 1e8 f64
  a ← n ⥊ 0.5‿1.5‿2.25‿¯7.5
  t ← •MonoTime@ ⋄ (⌈´ a) Rep t
; w≡"add" ?                                  # a+b over 1e8 i32, i32 result
  a ← n ⥊ 100000‿2‿3 ⋄ b ← n ⥊ 7‿200000‿¯5‿11
  {𝕊: a+b} _arr @
; w≡"scan" ?                                 # +` over 1e8 i32; every prefix fits i32
  a ← n ⥊ 100000‿¯99999‿0
  {𝕊: +`a} _arr @
; •Out "usage: sum|fma|max|add|scan" }
