// Validation only. Fix the release's random source before TreeAnnotator
// creates any clade fingerprints. No release bytecode or options are edited.
import java.util.Arrays;

class TreeTie {
    public static void main(String[] args) throws Exception {
        long seed = Long.parseLong(args[0]);
        dr.math.MathUtils.setSeed(seed);
        System.err.println("FIXED_FINGERPRINT_SEED\t" + seed);
        dr.app.tools.treeannotator.TreeAnnotator.main(Arrays.copyOfRange(args, 1, args.length));
    }
}
