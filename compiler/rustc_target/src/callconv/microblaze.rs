use rustc_abi::{CanonAbi, Reg, TyAbiInterface};

use crate::callconv::{ArgAbi, ComputeCallConv, Uniform};

pub(crate) struct MicroBlazeCallConv;

impl<'a, Ty, C> ComputeCallConv<'a, Ty, C> for MicroBlazeCallConv
where
    Ty: TyAbiInterface<'a, C> + Copy,
{
    fn new(_cx: &C, _conv: CanonAbi, _c_variadic: bool) -> Self {
        Self
    }

    fn compute_ret_abi(&mut self, cx: &C, ret: &mut ArgAbi<'a, Ty>) {
        if ret.layout.is_aggregate() || ret.layout.pass_indirectly_in_non_rustic_abis(cx) {
            ret.make_indirect();
        } else {
            ret.extend_integer_width_to(32);
        }
    }

    fn compute_arg_abi(&mut self, cx: &C, arg: &mut ArgAbi<'a, Ty>, _is_vararg: bool) {
        if arg.layout.pass_indirectly_in_non_rustic_abis(cx) {
            arg.make_indirect();
        } else if arg.layout.is_aggregate() && arg.layout.is_sized() {
            arg.cast_to(Uniform::new(Reg::i32(), arg.layout.size));
        } else {
            arg.extend_integer_width_to(32);
        }
    }
}
