int counter = 10;
int table[4] = {1, 2, 3, 4};

int bump(int by) {
    counter += by;
    return counter;
}

int sum(const int *p, int n) {
    int total = 0;
    for (int i = 0; i < n; i++)
        total += p[i];
    return total;
}
