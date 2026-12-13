import sys, app
from langgraph.checkpoint.sqlite import SqliteSaver
with SqliteSaver.from_conn_string('state/checkpoints.sqlite') as s:
    g=app.build(s); v=g.get_state(app.THREAD).values
    for i,a in v['apps'].items():
        print(i, a.get('decision'), a.get('reason'), a.get('score'), a.get('grade'), a.get('eds_eur'), a.get('nocf_eur'), a.get('dscr'), a.get('amount'), a.get('monthly_payment'), a.get('revenue_check'))
    if len(sys.argv)>1:
        for t in v['apps'][sys.argv[1]].get('transactions',[]): print('  ',t['category'].ljust(18),t['amount'].rjust(12),t['description'])
