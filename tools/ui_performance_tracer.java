// Development only. The release JAR supplies the UI, import and analysis.
// Export component geometry and selection indices only. XTEST drives input.
package tracer.application;

import dr.inference.trace.LogFileTraces;
import dr.inference.trace.TraceException;
import dr.inference.trace.TraceList;
import java.awt.Component;
import java.awt.Point;
import java.awt.Rectangle;
import java.io.BufferedReader;
import java.io.File;
import java.io.InputStreamReader;
import java.util.ArrayList;
import java.util.List;
import javax.swing.JTabbedPane;
import javax.swing.JTable;
import javax.swing.SwingUtilities;
import static tracer.application.TraceDriver.*;

class PerformanceTracer {
    static JTable statistics, traces;
    static JTabbedPane tabs;

    static void send(String message) {
        System.out.println("UI_PROBE " + message);
        System.out.flush();
    }

    static void bounds(String tag, Component component, Rectangle r) {
        Point p = r.getLocation();
        SwingUtilities.convertPointToScreen(p, component);
        send(tag + " " + p.x + " " + p.y + " " + r.width + " " + r.height);
    }

    static void report() {
        send("selected " + tabs.getSelectedIndex() + " " + traces.getSelectedRowCount() +
             " " + statistics.getSelectedRow() + " " + statistics.getSelectedRowCount());
    }

    static void run(String[] args) throws Exception {
        int removed = Integer.parseInt(args[0]);
        int retained = Integer.parseInt(args[1]);
        int columns = Integer.parseInt(args[2]);
        List<LogFileTraces> loaded = new ArrayList<>();
        int rejects = 0;
        for (int i = 3; i < args.length; i++) {
            File f = new File(args[i]);
            LogFileTraces t = new LogFileTraces(f.getName(), f);
            try {
                t.loadTraces();
            } catch (TraceException ex) {
                String message = String.valueOf(ex.getMessage());
                String reason = message.contains("step") || message.contains("spacing") ||
                                message.contains("interval") ? "spacing" : "other";
                send("reject " + (i - 3) + " " + reason);
                rejects++;
                continue;
            }
            t.setBurnIn(removed * t.getStepSize());
            if (t.getBurninStateCount() != removed || t.getStateCount() != retained ||
                t.getTraceCount() != columns) throw new IllegalStateException("different workload");
            loaded.add(t);
        }
        if (rejects > 0) {
            send("rejected " + rejects);
            return;
        }
        start();
        edt(() -> {
            frame.setBounds(80, 50, 1440, 900);
            for (LogFileTraces t : loaded) frame.analyseTraceList(t);
            return null;
        });
        // TracerFrame.processTraces calls addTraceList immediately. Defer that
        // step until the stock worker has built the first integer trace's
        // frequency counter or the release can throw in FrequencyPanel.
        waitUntil("individual statistics", () -> {
            for (LogFileTraces t : loaded) if (!ready(t)) return false;
            return true;
        }, 120000);
        edt(() -> {
            for (LogFileTraces t : loaded) frame.addTraceList(t);
            return null;
        });
        waitUntil("combined statistics", () -> {
            for (LogFileTraces t : loaded) if (!ready(t)) return false;
            return loaded.size() == 1 || ready((TraceList) field(frame, "combinedTraces"));
        }, 120000);
        edt(() -> {
            for (LogFileTraces t : loaded) {
                for (int i = 0; i < t.getTraceCount(); i++)
                    if (t.getCorrelationStatistics(i).getSize() != retained)
                        throw new IllegalStateException("different retained count");
            }
            statistics = (JTable) field(frame, "statisticTable");
            traces = (JTable) field(frame, "traceTable");
            tabs = (JTabbedPane) field(field(frame, "tracePanel"), "tabbedPane");
            traces.setRowSelectionInterval(0, loaded.size() - 1);
            statistics.setRowSelectionInterval(0, 0);
            statistics.scrollRectToVisible(statistics.getCellRect(0, 0, true));
            return null;
        });
        flushUI();
        edt(() -> {
            send("workload " + statistics.getRowCount() + " " + loaded.size() * retained);
            for (int i = 0; i < 12; i++) {
                Rectangle r = statistics.getCellRect(i, 0, true);
                if (statistics.getVisibleRect().contains(r)) bounds("row" + i, statistics, r);
            }
            for (int i = 0; i < tabs.getTabCount(); i++)
                bounds("tab" + i, tabs, tabs.getBoundsAt(i));
            bounds("panel", tabs, tabs.getSelectedComponent().getBounds());
            report();
            return null;
        });
        BufferedReader input = new BufferedReader(new InputStreamReader(System.in));
        while ("state".equals(input.readLine())) {
            edt(() -> {report(); return null;});
        }
    }

    public static void main(String[] args) {
        try {
            run(args);
            System.exit(0);
        } catch (Throwable ex) {
            ex.printStackTrace();
            send("failed " + ex.getClass().getSimpleName());
            System.exit(1);
        }
    }
}
