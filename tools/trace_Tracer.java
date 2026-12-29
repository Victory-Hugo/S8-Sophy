// Development only. Runs against the unchanged Tracer v1.7.2 release JAR.
// Package access allows invoking the same protected import used by TracerApp.
package tracer.application;

import dr.inference.trace.*;
import tracer.traces.TracePanel;
import java.awt.*;
import java.awt.datatransfer.DataFlavor;
import java.io.*;
import java.lang.reflect.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.time.*;
import java.util.*;
import java.util.List;
import java.util.concurrent.Callable;
import java.util.concurrent.FutureTask;
import java.util.function.Predicate;
import javax.swing.*;

class TraceDriver {
    static TracerFrame frame;
    static Path output;
    static long startup;
    static BufferedWriter audit;
    static final long started=System.nanoTime();

    static <T> T edt(Callable<T> method) throws Exception {
        if (SwingUtilities.isEventDispatchThread()) return method.call();
        FutureTask<T> task=new FutureTask<>(method);
        SwingUtilities.invokeAndWait(task);
        return task.get();
    }
    static void flushUI() throws Exception {
        edt(()->{Toolkit.getDefaultToolkit().sync();return null;});
    }
    static String name(Class<?> type) throws Exception {
        return Paths.get(type.getProtectionDomain().getCodeSource().getLocation().toURI()).getFileName().toString();
    }
    static void start() throws Exception {
        TracerApp.main(new String[0]);
        frame=edt(()->{
            for (Frame window:Frame.getFrames()) {
                if(window.isShowing() && window instanceof TracerFrame) return (TracerFrame)window;
            }
            throw new IOException("empty Tracer window not visible");
        });
        flushUI();
        startup=System.nanoTime()-started;
        System.out.printf(Locale.ROOT,"TRACER_READY\tversion=1.7.2\tclass=%s\tjar=%s\tdistribution=%s\tcorrelation=%s\tjava=%s\tstartup_ns=%d%n",
            frame.getClass().getName(),name(TracerApp.class),name(TraceDistribution.class),name(TraceCorrelation.class),System.getProperty("java.version"),startup);
        System.out.flush();
    }
    static void launch(String mode,File file,long burn,Path target)throws Exception{
        String name="Synthetic reference";
        if(mode.equals("argv")){
            TracerApp.main(new String[]{file.getAbsolutePath()});
        }else if(mode.equals("embedded")){
            InstantiableTracerApp.loadNonExitingTracerInstance(name,file.getAbsolutePath(),burn);
        }else{
            InstantiableTracerApp.loadExitingTracerInstance(name,file.getAbsolutePath(),burn);
        }
        waitUntil(mode,()->{
            for(Frame window:Frame.getFrames()){
                if(window instanceof TracerFrame){
                    frame=(TracerFrame)window;
                    // An embedded frame is registered by AWT before the
                    // constructor initializes traceLists. Wait on the EDT
                    // until the actual analysis has finished loading.
                    List<LogFileTraces> loaded=files();
                    if(loaded!=null && !loaded.isEmpty() && ready(loaded.get(0)))return true;
                }
            }
            return false;
        },20000);
        LogFileTraces t=edt(()->files().get(0));
        save(t,target);
        System.out.println("LAUNCH\t"+mode+"\t"+t.getBurnIn()+"\t"+t.getBurninStateCount()+"\t"+t.getTraceCount());
    }
    static void rename(File file,long burn,Path target)throws Exception{
        openFile(file);
        waitUntil("load original parameters",()->!files().isEmpty()&&ready(files().get(0)),30000);
        LogFileTraces t=edt(()->files().get(0));
        edt(()->{frame.setBurnIn(0,burn);return null;});
        waitUntil("rename burn-in",()->ready(t)&&t.getBurnIn()==burn,30000);
        selected(0);
        try{
            edt(()->{
                JTable table=(JTable)field(frame,"statisticTable");
                if(!table.isCellEditable(0,0))throw new IOException("trace name should be editable");
                table.setValueAt("Posterior scale",0,0);
                return null;
            });
        }catch(java.util.concurrent.ExecutionException e){
            // Store the stock failure as well as the mutated log model.
            if(!(e.getCause() instanceof IndexOutOfBoundsException))throw e;
            e.getCause().printStackTrace();
        }
        save(t,target);
        System.out.println("RENAME\t"+t.getTraceName(0)+"\t"+t.getTraceIndex("Posterior scale"));
    }
    static void save(TraceList t,Path path) throws Exception {
        try(BufferedWriter w=Files.newBufferedWriter(path,StandardCharsets.UTF_8,StandardOpenOption.CREATE_NEW)){
            w.write("column\ttype\tcount\tmean\tmcse\tsd\tvariance\tmedian\thpd95_low\thpd95_high\thpd50_low\thpd50_high\tact\tess\tgeometric_mean\tmin\tmax\tq1\tq3\tcpd95_low\tcpd95_high\n");
            for(int i=0;i<t.getTraceCount();i++){
                TraceCorrelation s=t.getCorrelationStatistics(i);
                if(s==null)throw new IOException("unfinished parameter "+i);
                double[] v={s.getMean(),s.getStdErrorOfMean(),s.getStdError(),s.getVariance(),s.getMedian(),
                  s.getLowerHPD(),s.getUpperHPD(),s.getHpdLowerCustom(),s.getHpdUpperCustom(),s.getACT(),s.getESS(),
                  s.hasGeometricMean()?s.getGeometricMean():Double.NaN,s.getMinimum(),s.getMaximum(),s.getQ1(),s.getQ3(),
                  s.getLowerCPD(),s.getUpperCPD()};
                w.write(t.getTraceName(i)+"\t"+s.getTraceType()+"\t"+s.getSize());
                for(double x:v)w.write("\t"+Double.toString(x));
                w.newLine();
            }
        }
    }
    static void bench(File input,long burn,Path target) throws Exception {
        // Use the same release methods in the order of the file and analysis
        // workers. Explicit burn-in must precede analyseTrace: the stock GUI
        // otherwise rounds down from lastState/10 and schedules extra work.
        long start=System.nanoTime();
        LogFileTraces t=new LogFileTraces(input.getName(),input);
        t.loadTraces();
        long loaded=System.nanoTime();
        long implicit=t.getBurnIn();
        t.setBurnIn(burn);
        for(int i=0;i<t.getTraceCount();i++)t.analyseTrace(i);
        long complete=System.nanoTime();
        save(t,target);
        long closed=System.nanoTime();
        System.out.printf(Locale.ROOT,
            "TRACER_RESULT\tcolumns=%d\tcount=%d\tstep=%d\tburn_states=%d\tburn_samples=%d\tdefault_burn_states=%d\tmax_state=%d\tparse_ns=%d\tready_ns=%d\tclosed_ns=%d%n",
            t.getTraceCount(),t.getStateCount(),t.getStepSize(),t.getBurnIn(),t.getBurninStateCount(),implicit,t.getMaxState(),loaded-start,complete-start,closed-start);
        System.out.flush();
    }
    static Object field(Object o,String name) throws Exception {
        Field f=o.getClass().getDeclaredField(name);
        f.setAccessible(true);
        return f.get(o);
    }
    static synchronized void log(Object...fields) throws IOException {
        for(int i=0;i<fields.length;i++){
            if(i>0)audit.write("\t");
            audit.write(String.valueOf(fields[i]).replace('\n',' ').replace('\r',' ').replace('\t',' '));
        }
        audit.newLine();
        audit.flush();
    }
    static void walk(Component c,List<Component> dst) {
        dst.add(c);
        if(c instanceof Container) for(Component nested:((Container)c).getComponents())walk(nested,dst);
    }
    static List<Component> children(Component c) {
        List<Component> dst=new ArrayList<>();
        walk(c,dst);
        return dst;
    }
    static void inspect(String phase,Component root)throws Exception{
        edt(()->{
            for(Component c:children(root)){
                if(!c.isShowing())continue;
                if(c instanceof AbstractButton){
                    AbstractButton b=(AbstractButton)c;
                    if(b.getText()!=null||b.getToolTipText()!=null)log(phase,"button",b.getText(),b.isEnabled(),b.isSelected(),b.getToolTipText());
                }else if(c instanceof JComboBox){
                    JComboBox<?> box=(JComboBox<?>)c;
                    List<String> options=new ArrayList<>();
                    for(int i=0;i<box.getItemCount();i++)options.add(String.valueOf(box.getItemAt(i)));
                    log(phase,"combo",box.getSelectedItem(),box.isEnabled(),box.getSelectedIndex(),String.join("|",options));
                }else if(c instanceof JTextField){
                    JTextField text=(JTextField)c;
                    log(phase,"text",text.getText(),text.isEnabled(),text.isEditable(),text.getToolTipText());
                }else if(c instanceof JTabbedPane){
                    JTabbedPane tabs=(JTabbedPane)c;
                    for(int i=0;i<tabs.getTabCount();i++)log(phase,"tab",tabs.getTitleAt(i),tabs.isEnabledAt(i),i==tabs.getSelectedIndex(),i);
                }
            }
            return null;
        });
    }
    static void menuState(String phase)throws Exception{
        inspectMenu(phase,frame);
        inspect(phase,frame);
        edt(()->{
            JTable statistics=(JTable)field(frame,"statisticTable");
            JTable traces=(JTable)field(frame,"traceTable");
            log(phase,"cell","parameter name",statistics.getRowCount()>0&&statistics.isCellEditable(0,0),statistics.getRowCount(),"");
            log(phase,"cell","file burn-in",traces.getRowCount()>0&&traces.isCellEditable(0,2),traces.getRowCount(),"");
            if(traces.getRowCount()>files().size()&&!files().isEmpty())
                log(phase,"cell","combined burn-in",traces.isCellEditable(files().size(),2),traces.getRowCount(),"");
            return null;
        });
    }
    static void inspectMenu(String phase,JFrame owner)throws Exception{
        edt(()->{
            JMenuBar bar=owner.getJMenuBar();
            if(bar==null)return null;
            for(int i=0;i<bar.getMenuCount();i++){
                JMenu m=bar.getMenu(i);
                for(int j=0;j<m.getItemCount();j++){
                    JMenuItem item=m.getItem(j);
                    if(item!=null)log(phase,"menu",m.getText()+"/"+item.getText(),item.isEnabled(),item.getAccelerator(),item.getActionCommand());
                }
            }
            return null;
        });
    }
    static void waitUntil(String description,Callable<Boolean> ready,long timeoutMs)throws Exception {
        long end=System.nanoTime()+timeoutMs*1000000L;
        while(!edt(ready)){
            if(System.nanoTime()>=end)throw new IOException("timeout: "+description);
            Thread.sleep(10);
        }
    }
    static boolean ready(TraceList t) {
        if(t==null||t.getTraceCount()==0)return false;
        for(int i=0;i<t.getTraceCount();i++)if(t.getCorrelationStatistics(i)==null)return false;
        return true;
    }
    static void selected(int...indices)throws Exception{
        edt(()->{
            JTable t=(JTable)field(frame,"statisticTable");
            t.getSelectionModel().setValueIsAdjusting(true);t.clearSelection();
            for(int i:indices)t.addRowSelectionInterval(i,i);
            t.getSelectionModel().setValueIsAdjusting(false);
            return null;
        });
        flushUI();
    }
    static void exportPanel(int id,String prefix)throws Exception{
        TracePanel p=(TracePanel)field(frame,"tracePanel");
        String tab=edt(()->{
           JTabbedPane tabs=(JTabbedPane)field(p,"tabbedPane");
           tabs.setSelectedIndex(id);
           return tabs.getTitleAt(id);
        });
        flushUI();
        inspect(prefix+"."+tab,p);
        try{
            String table=edt(p::getExportDataTableText);
            Files.writeString(output.resolve(prefix+"-"+id+".tsv"),table);
            String copied=edt(()->{
                frame.doCopy();
                return (String)Toolkit.getDefaultToolkit().getSystemClipboard().getData(DataFlavor.stringFlavor);
            });
            log(prefix,"export",tab,true,table.length(),"copyMatches="+table.equals(copied));
        }catch(Exception e){log(prefix,"export",tab,false,e.getClass().getName(),e.getCause());}
    }
    static void exportMatrix(String prefix)throws Exception{
        edt(()->{
            Object panel=field(field(frame,"tracePanel"),"jointDensityPanel");
            Object grid=field(panel,"gridJointDensityPanel");
            dr.app.gui.chart.JGridChart chart=(dr.app.gui.chart.JGridChart)field(grid,"correlationChart");
            try(BufferedWriter out=Files.newBufferedWriter(output.resolve(prefix+"-plots.tsv"),StandardCharsets.UTF_8,StandardOpenOption.CREATE_NEW)){
                out.write("ordinal\tname\tx\ty\tcount\tfirst_x\tfirst_y\tweight\n");
                for(int i=0;i<chart.getPlotCount();i++){
                    dr.app.gui.chart.Plot plot=chart.getPlot(i);
                    dr.stats.Variate a=plot.getXData(),b=plot.getYData();
                    int n=a.getCount();
                    if(n!=b.getCount())throw new IOException("unaligned matrix plot");
                    double[] x=new double[n], y=new double[n];
                    for(int j=0;j<n;j++){
                        x[j]=((Number)a.get(j)).doubleValue();
                        y[j]=((Number)b.get(j)).doubleValue();
                    }
                    // Calls the exact release statistic invoked by CorrelationPlot.paintData.
                    double weight=dr.stats.DiscreteStatistics.covariance(x,y);
                    out.write(i+"\t"+plot.getName()+"\t"+plot.getXLocation()+"\t"+plot.getYLocation()+"\t"+n+
                              "\t"+x[0]+"\t"+y[0]+"\t"+weight+"\n");
                }
            }
            log(prefix,"plots","CorrelationPlot",true,chart.getPlotCount(),"dr.stats.DiscreteStatistics.covariance");
            return null;
        });
    }
    static void action(String key,Action action,Path target)throws Exception{
        SwingUtilities.invokeLater(()->action.actionPerformed(new java.awt.event.ActionEvent(frame,0,key)));
        waitUntil(key,()->{
           for(Window w:Window.getWindows()){
              if(w instanceof FileDialog && w.isShowing()){
                 FileDialog d=(FileDialog)w;
                 d.setDirectory(target.getParent().toString());
                 d.setFile(target.getFileName().toString());
                 d.setVisible(false);
                 return true;
              }
           }
           return false;
        },5000);
        flushUI();
        waitUntil("write "+key,()->Files.exists(target)&&Files.size(target)>0,5000);
        log("single","file",key,true,Files.size(target),target.getFileName());
    }
    static void rejected(String key,Action action)throws Exception{
        if(!action.isEnabled())throw new IOException("unexpected disabled action "+key);
        FutureTask<Void> task=new FutureTask<>(()->{
            action.actionPerformed(new java.awt.event.ActionEvent(frame,0,key));
            return null;
        });
        SwingUtilities.invokeLater(task);
        // Lineages and Time Density warn but continue into a second dialog.
        waitUntil(key,()->{
            for(Window w:Window.getWindows())if(w instanceof Dialog&&w.isShowing()){
                Dialog d=(Dialog)w;
                inspect(key,d);
                log("dialog","open",key,true,d.getTitle(),"cancel");
                for(Component child:children(d))if(child instanceof JOptionPane&&((JOptionPane)child).getMessage() instanceof String)
                    log("dialog","message",key,true,d.getTitle(),((JOptionPane)child).getMessage());
                for(String label:new String[]{"Cancel","No","Close","OK"})for(Component child:children(d)){
                    if(child instanceof JButton&&label.equals(((JButton)child).getText())&&child.isEnabled()){
                        ((JButton)child).doClick(0);
                        return false;
                    }
                }
                d.dispose();
                return false;
            }
            return task.isDone();
        },5000);
        task.get();
    }
    static void dialog(String key,Action action,boolean confirm)throws Exception{
        if(!action.isEnabled()){log("dialog","disabled",key,false,"","");return;}
        SwingUtilities.invokeLater(()->action.actionPerformed(new java.awt.event.ActionEvent(frame,0,key)));
        try{
          waitUntil(key,()->{
            for(Window w:Window.getWindows()) if(w instanceof Dialog&&w.isShowing()){
                Dialog d=(Dialog)w;
                if("temporal".equals(key)){
                   String[] preset={"Sophy reference","100","0.0","8.0"};
                   int n=0;
                   for(Component c:children(d))if(c instanceof JTextField && c.isShowing())((JTextField)c).setText(preset[n++]);
                }
                if("demographic".equals(key)||"skyline".equals(key)){
                    for(Component c:children(d))if(c instanceof JComboBox && c.isShowing()){
                       JComboBox<?> combo=(JComboBox<?>)c;
                       if(combo.getItemCount()>0&&Set.of("Constant Population","Stepwise (Constant)").contains(combo.getItemAt(0).toString())){
                           for(int i=0;i<combo.getItemCount();i++){
                               combo.setSelectedIndex(i);inspect(key+"."+i,d);
                           }
                           combo.setSelectedIndex(0);break;
                       }
                    }
                }
                inspect(key,d);
                for(Component child:children(d))if(child instanceof JOptionPane&&((JOptionPane)child).getMessage() instanceof String)
                    log("dialog","message",key,true,d.getTitle(),((JOptionPane)child).getMessage());
                log("dialog","open",key,true,d.getTitle(),confirm?"confirm":"cancel");
                String[] labels=confirm?new String[]{"OK","Create","Continue"}:new String[]{"Cancel","Close","OK"};
                for(String s:labels)for(Component child:children(d)){
                   if(child instanceof JButton&&s.equals(((JButton)child).getText())&&child.isEnabled()){
                     ((JButton)child).doClick(0);return true;
                   }
                }
                d.dispose();return true;
            }
            return false;
          },3000);
        }catch(IOException ex){log("dialog","open",key,false,ex.toString(),"");}
        flushUI();
    }
    static void button(Container owner, String phase, String label,boolean dialog)throws Exception{
        AbstractButton b=edt(()->{
            for(Component c:children(owner))if(c instanceof AbstractButton&&c.isShowing()&&label.equals(((AbstractButton)c).getText())){
                AbstractButton candidate=(AbstractButton)c;
                log(phase,"invoke",label,c.isEnabled(),candidate.isSelected(),"");
                return candidate;
            }
            throw new IOException("missing button "+phase+" / "+label);
        });
        if(!b.isEnabled())return;
        if(dialog){
            SwingUtilities.invokeLater(()->b.doClick(0));
            waitUntil("inspect "+phase,()->{
                for(Window w:Window.getWindows())if(w instanceof Dialog&&w.isShowing()){
                    inspect(phase,w);
                    log(phase,"title",((Dialog)w).getTitle(),true,"","");
                    for(Component c:children(w))if(c instanceof JButton&&"Cancel".equals(((JButton)c).getText())){
                        ((JButton)c).doClick(0);
                        return true;
                    }
                    w.dispose();
                    return true;
                }
                return false;
            },3000);
        }else{
            edt(()->{b.doClick(0);return null;});
        }
        flushUI();
    }
    static void choices(Container owner,String phase,String first)throws Exception{
        JComboBox<?> menu=edt(()->{
            for(Component c:children(owner))if(c instanceof JComboBox&&c.isShowing()){
                JComboBox<?> box=(JComboBox<?>)c;
                if(box.getItemCount()>0&&first.equals(String.valueOf(box.getItemAt(0))))return box;
            }
            throw new IOException("missing menu "+phase+" / "+first);
        });
        if(!menu.isEnabled()){log(phase,"invoke",first,false,"","");return;}
        int selected=edt(menu::getSelectedIndex);
        for(int k=0;k<menu.getItemCount();k++){
            final int index=k;
            edt(()->{
                menu.setSelectedIndex(index);
                log(phase,"invoke",menu.getSelectedItem(),menu.isEnabled(),menu.getSelectedIndex(),first);
                return null;
            });
            flushUI();
        }
        edt(()->{menu.setSelectedIndex(selected);return null;});
    }
    static void filter(String key)throws Exception{
        boolean clear=key.startsWith("cleared");
        String operation=clear?"Remove All Filters":"Apply Filter Changes";
        Action apply=frame.getConditionalPosteriorDistAction();
        SwingUtilities.invokeLater(()->apply.actionPerformed(new java.awt.event.ActionEvent(frame,0,operation)));
        waitUntil(operation,()->{
            for(Window w:Window.getWindows())if(w instanceof Dialog&&w.isShowing()){
                for(Component p:children(w))if(p.getClass().getSimpleName().equals("FilterListPanel")){
                    Map<?,?> panels=(Map<?,?>)field(p,"filterPanels");
                    if(panels.size()!=files().get(0).getTraceCount())return false;
                    if(!clear){
                        JTable table=(JTable)field(p,"traceFilterTable");
                        table.setRowSelectionInterval(0,0);
                        Object ranges=panels.get("theta");
                        ((JTextField)field(ranges,"minField")).setText("23.0");
                        ((JTextField)field(ranges,"maxField")).setText("26.0");
                        if(key.equals("multi-numeric")){
                            int k=files().get(0).getTraceIndex("beta");
                            table.setRowSelectionInterval(k,k);
                            Object bounds=panels.get("beta");
                            ((JTextField)field(bounds,"minField")).setText("3.1");
                            ((JTextField)field(bounds,"maxField")).setText("5.8");
                        }
                        if(key.equals("multi-filter")){
                            int k=files().get(0).getTraceIndex("category");
                            table.setRowSelectionInterval(k,k);
                            Object groups=panels.get("category");
                            JList<?> all=(JList<?>)field(groups,"allValues");
                            all.clearSelection();
                            for(int i=0;i<all.getModel().getSize();i++){
                                String s=all.getModel().getElementAt(i).toString();
                                if(s.equals("blue")||s.equals("red"))all.addSelectionInterval(i,i);
                            }
                            for(Component c:children((Component)groups)){
                                if(c instanceof JButton&&"Select >>>".equals(((JButton)c).getText()))((JButton)c).doClick(0);
                            }
                        }
                    }
                    inspect("conditional."+key,w);
                    for(Component c:children(w))if(c instanceof JButton&&operation.equals(((JButton)c).getText())){
                        ((JButton)c).doClick(0);return true;
                    }
                }
            }
            return false;
        },5000);
        flushUI();
        // The release compares categorical labels against numeric codes.
        // Preserve the resulting modal error. Its cached table is not a reference.
        boolean failed=edt(()->{
            for(Window w:Window.getWindows())if(w instanceof Dialog&&w.isShowing()&&"Filter Error".equals(((Dialog)w).getTitle())){
                for(Component child:children(w))if(child instanceof JOptionPane){
                    Object error=((JOptionPane)child).getMessage();
                    log("conditional."+key,"error","Filter Error",false,error,operation);
                    Files.writeString(output.resolve(key+".error"),String.valueOf(error),StandardOpenOption.CREATE_NEW);
                    if(!key.equals("multi-filter"))throw new IOException("unexpected filter error: "+error);
                }
                w.dispose();
                return true;
            }
            return false;
        });
        flushUI();
        waitUntil("recompute "+operation,()->ready(files().get(0)),15000);
        LogFileTraces t=edt(()->files().get(0));
        save(t,output.resolve(key+(failed?".stale":"")+".tsv"));
        log("conditional","action",operation,true,t.getCorrelationStatistics(0).getSize(),t.getCorrelationStatistics(0).getMean());
    }
    static void openFile(File input)throws Exception{
        SwingUtilities.invokeLater(frame::doImport);
        waitUntil("file picker",()->{
            for(Window w:Window.getWindows()) if(w.isShowing()) for(Component c:children(w)){
              if(c instanceof JFileChooser){
                JFileChooser chooser=(JFileChooser)c;
                chooser.setSelectedFiles(new File[]{input});
                chooser.approveSelection();return true;
              }
            }
            return false;
        },5000);
    }
    @SuppressWarnings("unchecked")
    static List<LogFileTraces> files() throws Exception{return (List<LogFileTraces>)field(frame,"traceLists");}
    static void gui(File input,long burn,Path dir)throws Exception{
        output=dir.toAbsolutePath();
        Files.createDirectories(output);
        audit=Files.newBufferedWriter(output.resolve("ui.tsv"),StandardCharsets.UTF_8,StandardOpenOption.CREATE_NEW);
        log("phase","kind","name","enabled","value","details");
        menuState("empty");
        log("help","URL","Help",true,jam.framework.Application.getHelpURLString(),"local inspection; no network");
        log("help","URL","Website",true,jam.framework.Application.getWebsiteURLString(),"local inspection; no network");
        edt(()->{
            jam.framework.Application.getApplication().doAbout();
            for(Frame f:Frame.getFrames())if(f instanceof jam.framework.AboutBox&&f.isShowing()){
                log("help","about",f.getTitle(),true,jam.framework.Application.getAboutString().contains("v1.7.2"),"");
                f.dispose();
            }
            return null;
        });
        dialog("preferences",jam.framework.Application.getApplication().getPreferencesAction(),false);
        long start=System.nanoTime();
        openFile(input);
        waitUntil("all statistics",()->!files().isEmpty()&&ready(files().get(0)),120000);
        LogFileTraces t=edt(()->files().get(0));
        long stop=System.nanoTime();
        log("single","import",input.getName(),true,t.getBurnIn(),"elapsed_ns="+(stop-start));
        save(t,output.resolve("default.tsv"));
        edt(()->{frame.setBurnIn(0,burn);return null;});
        waitUntil("explicit burn-in",()->ready(t)&&t.getBurnIn()==burn,30000);
        save(t,output.resolve("explicit.tsv"));
        selected(0);
        menuState("single");
        exportPanel(0,"single");
        button(frame,"estimates.setup","Setup...",true);
        choices(frame,"estimates.bins","10");
        exportPanel(1,"single");
        button(frame,"density.setup","Setup...",true);
        choices(frame,"density.legend","None");
        choices(frame,"density.color","Trace");
        for (String setting:new String[]{"Histogram","Violin","Box and whisker","KDE"}){
            edt(()->{
              for(Component c:children(frame)) if(c instanceof JComboBox && c.isShowing()){
                JComboBox<?> combo=(JComboBox<?>)c;
                if(combo.getItemCount()==4&&"KDE".equals(String.valueOf(combo.getItemAt(0)))){
                    for(int j=0;j<4;j++)if(setting.equals(combo.getItemAt(j).toString())){combo.setSelectedIndex(j);break;}
                }
              }
              return null;
            });
            exportPanel(1,setting.replace(' ','-'));
        }
        exportPanel(3,"single");
        choices(frame,"trace.legend","None");
        choices(frame,"trace.color","Trace");
        for(String setting:new String[]{"Show Burn-in","Sample only","Draw line plot"}){
            edt(()->{
               for(Component c:children(frame))if(c instanceof JCheckBox&&c.isShowing()&&setting.equals(((JCheckBox)c).getText()))((JCheckBox)c).doClick(0);
               return null;
            });
            exportPanel(3,setting.replace(' ','-'));
        }
        action("table",frame.getExportDataTableAction(),output.resolve("table.tsv"));
        action("raw",frame.getExportRawDataAction(),output.resolve("raw.tsv"));
        action("pdf",frame.getExportPDFAction(),output.resolve("chart.pdf"));
        if(t.getTraceCount()>1){
           selected(0,1);menuState("paired");
           exportPanel(0,"paired");
           choices(frame,"estimates.display","box and whisker");
           exportPanel(1,"paired");
           exportPanel(2,"paired");
           button(frame,"scatter.setup","Setup...",true);
           for(String setting:new String[]{"Sample only","Draw as points","Use translucency"}){
               button(frame,"scatter",setting,false);
               exportPanel(2,"scatter-"+setting.replace(' ','-'));
           }
           exportPanel(3,"paired");
        }
        if(t.getTraceCount()>2){
           selected(0,1,2);exportPanel(2,"matrix");
           exportMatrix("matrix");
           button(frame,"matrix","Show points",false);
           exportPanel(2,"matrix-points");
        }
        int discrete=t.getTraceIndex("integer"), category=t.getTraceIndex("category");
        if(discrete>=0&&category>=0){
           selected(category);exportPanel(0,"category");exportPanel(1,"category");
           selected(discrete,category);exportPanel(2,"discrete");
           selected(0,category);exportPanel(2,"grouped");
           choices(frame,"grouped.display","box and whisker");
           button(frame,"grouped.setup","Setup...",true);
           selected(discrete);
           for(String button:new String[]{"realButton","temporalButton","realButton","integerButton","categoricalButton"}){
               edt(()->{((JButton)field(frame,button)).doClick(0);return null;});
               log("type","change",button,true,t.getTrace(discrete).getTraceType(),discrete);
           }
           selected(0);
           edt(()->{frame.getReloadAction().actionPerformed(new java.awt.event.ActionEvent(frame,0,"reload"));return null;});
           waitUntil("reload",()->files().size()==1&&files().get(0)!=t&&ready(files().get(0)),30000);
           edt(()->{frame.setBurnIn(0,burn);return null;});
           waitUntil("reload burn-in",()->ready(files().get(0)),30000);
           save(edt(()->files().get(0)),output.resolve("reloaded.tsv"));
        }
        selected(0);
        dialog("demographic",frame.getDemographicAction(),false);
        dialog("skyline",frame.getBayesianSkylineAction(),false);
        dialog("skyride",frame.getGMRFSkyrideAction(),false);
        dialog("skygrid",frame.getSkyGridAction(),false);
        dialog("lineages",frame.getLineagesThroughTimeAction(),false);
        dialog("conditional",frame.getConditionalPosteriorDistAction(),false);
        if(t.getTraceIndex("theta")==0){
            filter("filtered");
            filter("multi-numeric");
            filter("cleared");
            if(category>=0){filter("multi-filter");filter("cleared-category");}
        }
        dialog("temporal",frame.getCreateTemporalAnalysisAction(),true);
        waitUntil("temporal action",()->frame.getAddDemographicAction().isEnabled(),3000);
        menuState("temporal");
        dialog("addDemographic",frame.getAddDemographicAction(),false);
        dialog("addSkyline",frame.getAddBayesianSkylineAction(),false);
        dialog("addDensity",frame.getAddTimeDensityAction(),false);
        openFile(input);
        waitUntil("multiple traces",()->files().size()==2&&ready(files().get(1))&&ready((TraceList)field(frame,"combinedTraces")),30000);
        edt(()->{frame.setBurnIn(1,burn);return null;});
        waitUntil("second burn-in",()->files().get(1).getBurnIn()==burn&&ready(files().get(1))&&ready((TraceList)field(frame,"combinedTraces")),30000);
        edt(()->{((JTable)field(frame,"traceTable")).setRowSelectionInterval(0,1);return null;});
        menuState("multiple");
        rejected("multiple-demographic",frame.getDemographicAction());
        rejected("multiple-skyline",frame.getBayesianSkylineAction());
        rejected("multiple-skyride",frame.getGMRFSkyrideAction());
        rejected("multiple-skygrid",frame.getSkyGridAction());
        rejected("multiple-lineages",frame.getLineagesThroughTimeAction());
        rejected("multiple-density",frame.getAddTimeDensityAction());
        rejected("multiple-conditional",frame.getConditionalPosteriorDistAction());
        selected(0);exportPanel(0,"multiple");exportPanel(3,"multiple");
        exportPanel(2,"across");
        selected(0,1);exportPanel(2,"across-matrix");exportMatrix("across-matrix");
        selected(0);
        edt(()->{((JTable)field(frame,"traceTable")).setRowSelectionInterval(2,2);return null;});
        menuState("combined");
        rejected("combined-conditional",frame.getConditionalPosteriorDistAction());
        save((TraceList)field(frame,"combinedTraces"),output.resolve("combined.tsv"));
        edt(()->{
            ((JTable)field(frame,"traceTable")).setRowSelectionInterval(1,1);
            frame.getRemoveTraceAction().actionPerformed(new java.awt.event.ActionEvent(frame,0,"remove"));return null;
        });
        waitUntil("remove",()->files().size()==1,5000);
        menuState("removed");
        audit.close();
    }
    public static void main(String[] args){
        try{
            if(args.length!=4)throw new IllegalArgumentException("bench|gui|rename|argv|embedded|embedded-exit input.log burnInStates output.tsv|dir");
            File f=new File(args[1]).getAbsoluteFile();
            long burn=Long.parseLong(args[2]);Path target=Paths.get(args[3]);
            if(Set.of("argv","embedded","embedded-exit").contains(args[0])){
                launch(args[0],f,burn,target);
                System.exit(0);
            }
            start();
            if("bench".equals(args[0]))bench(f,burn,target);
            else if("rename".equals(args[0]))rename(f,burn,target);
            else if("gui".equals(args[0]))gui(f,burn,target);
            else throw new IllegalArgumentException("unknown mode");
            System.exit(0);
        }catch(Throwable error){error.printStackTrace();System.exit(1);}
    }
}
